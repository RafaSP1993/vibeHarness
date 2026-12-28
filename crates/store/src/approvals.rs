//! Requests that wait for the user. Each one allows one exact action, once.

use domain::{Action, ActionHash, Effect, Host, Id, Labels};
use rusqlite::types::Type;
use rusqlite::{Connection, OptionalExtension, Params, Row, params};

use crate::audit::{self, Actor, Entry};
use crate::domains;
use crate::{Millis, Store, StoreError};

/// A request waits this long, so the user can be away.
const REQUEST_LIFE: Millis = 24 * 60 * 60 * 1000;
/// Once approved, it must be used within this time.
const APPROVED_LIFE: Millis = 60 * 1000;

/// A request, with exactly what the user has to see.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Approval {
    pub id: Id,
    pub action: Action,
    /// The conversation holds private data.
    pub private: bool,
    /// Always the hash of `action`.
    pub hash: ActionHash,
    pub created_at: Millis,
    pub expires_at: Millis,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Choice {
    AllowOnce,
    /// Also allows the exact host of the action from now on, in its project.
    AllowDomain,
    Deny,
}

#[derive(Debug, thiserror::Error)]
pub enum ApprovalError {
    #[error("the request has expired")]
    Expired,
    #[error("the request does not exist")]
    NotFound,
    /// It was already decided or used, or it is used before a decision.
    #[error("the request is not waiting for this")]
    NotPending,
    #[error("the action is not the one that was requested")]
    ActionChanged,
    #[error("the action does not send data to a domain")]
    DomainNotApplicable,
    #[error(transparent)]
    Store(#[from] StoreError),
}

impl Store {
    pub async fn request_approval(
        &self,
        action: Action,
        labels: Labels,
        now: Millis,
    ) -> Result<Approval, StoreError> {
        self.write(move |connection| request(connection, action, labels, now))
            .await
    }

    /// The requests that wait for the user, from the oldest.
    pub async fn pending_approvals(&self, now: Millis) -> Result<Vec<Approval>, StoreError> {
        self.write(move |connection| {
            expire_old(connection, now)?;
            pending(connection)
        })
        .await
    }

    /// Saves what the user chose. `hash` is the one of the action that the user saw.
    pub async fn decide_approval(
        &self,
        id: Id,
        hash: ActionHash,
        choice: Choice,
        now: Millis,
    ) -> Result<(), ApprovalError> {
        // The refusal goes inside `Ok`, because an `Err` would undo what the job saved.
        self.write(move |connection| {
            decide(connection, id, hash, choice, now).map_or_else(split, |()| Ok(Ok(())))
        })
        .await?
    }

    /// Uses an approval, just before the action runs. It works once.
    pub async fn consume_approval(
        &self,
        id: Id,
        action: &Action,
        now: Millis,
    ) -> Result<(), ApprovalError> {
        let hash = action.hash();
        self.write(move |connection| {
            consume(connection, id, hash, now).map_or_else(split, |()| Ok(Ok(())))
        })
        .await?
    }
}

/// Separates the failures of the database, which undo the job, from the refusals.
fn split(error: ApprovalError) -> Result<Result<(), ApprovalError>, StoreError> {
    match error {
        ApprovalError::Store(error) => Err(error),
        refusal => Ok(Err(refusal)),
    }
}

fn request(
    connection: &Connection,
    action: Action,
    labels: Labels,
    now: Millis,
) -> Result<Approval, StoreError> {
    let approval = Approval {
        id: Id::new(),
        hash: action.hash(),
        action,
        private: labels.private,
        created_at: now,
        expires_at: now.saturating_add(REQUEST_LIFE),
    };
    let action = &approval.action;
    let (effect, host) = match &action.effect {
        Effect::Inside => ("inside", None),
        Effect::SendOut { host } => ("send_out", Some(host.as_str())),
        Effect::ChangeOutside => ("change_outside", None),
    };
    connection.execute(
        "INSERT INTO approvals
             (id, project_id, instance_id, tool, arguments, effect, host, private, action_hash,
              status, created_at, expires_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, 'pending', ?10, ?11)",
        params![
            approval.id.to_string(),
            action.project_id.to_string(),
            action.instance_id.to_string(),
            action.tool,
            action.arguments,
            effect,
            host,
            approval.private,
            approval.hash.as_bytes(),
            approval.created_at,
            approval.expires_at,
        ],
    )?;
    record(connection, Actor::Model, "approval_requested", &approval)?;
    Ok(approval)
}

fn decide(
    connection: &Connection,
    id: Id,
    hash: ActionHash,
    choice: Choice,
    now: Millis,
) -> Result<(), ApprovalError> {
    let approval = open(connection, id, "pending", now)?;
    if approval.hash != hash {
        return Err(ApprovalError::ActionChanged);
    }
    let step = match choice {
        Choice::Deny => {
            close(connection, &id.to_string(), "denied")?;
            "approval_denied"
        }
        Choice::AllowOnce => {
            approve(connection, id, now)?;
            "approval_allowed"
        }
        Choice::AllowDomain => {
            let Effect::SendOut { host } = &approval.action.effect else {
                return Err(ApprovalError::DomainNotApplicable);
            };
            domains::allow(connection, approval.action.project_id, host)?;
            approve(connection, id, now)?;
            "approval_allowed_domain"
        }
    };
    Ok(record(connection, Actor::User, step, &approval)?)
}

fn consume(
    connection: &Connection,
    id: Id,
    hash: ActionHash,
    now: Millis,
) -> Result<(), ApprovalError> {
    let approval = open(connection, id, "approved", now)?;
    if approval.hash != hash {
        discard(connection, &id.to_string())?;
        return Err(ApprovalError::ActionChanged);
    }
    close(connection, &id.to_string(), "used")?;
    Ok(record(
        connection,
        Actor::Harness,
        "approval_used",
        &approval,
    )?)
}

/// Returns the approval if it has this status, is still on time and nobody changed it.
fn open(
    connection: &Connection,
    id: Id,
    expected: &str,
    now: Millis,
) -> Result<Approval, ApprovalError> {
    let id = id.to_string();
    let status: Option<String> = connection
        .query_row("SELECT status FROM approvals WHERE id = ?1", [&id], |row| {
            row.get(0)
        })
        .optional()
        .map_err(StoreError::from)?;
    match status.as_deref() {
        None => return Err(ApprovalError::NotFound),
        Some("expired") => return Err(ApprovalError::Expired),
        Some(status) if status != expected => return Err(ApprovalError::NotPending),
        Some(_) => {}
    }
    let approval = load(connection, &id)?.ok_or(ApprovalError::ActionChanged)?;
    if now >= approval.expires_at {
        expire(connection, &approval)?;
        return Err(ApprovalError::Expired);
    }
    Ok(approval)
}

fn pending(connection: &Connection) -> Result<Vec<Approval>, StoreError> {
    let sql = "SELECT id FROM approvals WHERE status = 'pending' ORDER BY id";
    load_all(connection, sql, [])
}

fn expire_old(connection: &Connection, now: Millis) -> Result<(), StoreError> {
    let sql = "SELECT id FROM approvals
               WHERE status IN ('pending', 'approved') AND expires_at <= ?1";
    load_all(connection, sql, [now])?
        .iter()
        .try_for_each(|approval| expire(connection, approval))
}

fn expire(connection: &Connection, approval: &Approval) -> Result<(), StoreError> {
    close(connection, &approval.id.to_string(), "expired")?;
    record(connection, Actor::Harness, "approval_expired", approval)
}

/// Loads the approvals whose id `sql` returns, one by one: a damaged one must not block the rest.
fn load_all(
    connection: &Connection,
    sql: &str,
    values: impl Params,
) -> Result<Vec<Approval>, StoreError> {
    let mut statement = connection.prepare(sql)?;
    let ids: Vec<String> = statement
        .query_map(values, |row| row.get(0))?
        .collect::<Result<_, _>>()?;
    ids.iter()
        .filter_map(|id| load(connection, id).transpose())
        .collect()
}

/// Loads an open approval. If someone changed its row, it discards it and returns `None`.
fn load(connection: &Connection, id: &str) -> Result<Option<Approval>, StoreError> {
    let sql = format!("SELECT {COLUMNS} FROM approvals WHERE id = ?1");
    match connection.query_row(&sql, [id], read) {
        Ok(approval) => Ok(Some(approval)),
        Err(error @ rusqlite::Error::SqliteFailure(..)) => Err(error.into()),
        Err(_) => {
            discard(connection, id)?;
            Ok(None)
        }
    }
}

/// Ends an approval that does not match its action.
fn discard(connection: &Connection, id: &str) -> Result<(), StoreError> {
    close(connection, id, "changed")?;
    let entry = Entry {
        actor: Actor::Harness,
        action: "approval_changed",
        object_id: Some(id.into()),
        args_hash: None,
    };
    audit::append(connection, &entry)
}

fn approve(connection: &Connection, id: Id, now: Millis) -> Result<(), StoreError> {
    connection.execute(
        "UPDATE approvals SET status = 'approved', expires_at = ?2 WHERE id = ?1",
        params![id.to_string(), now.saturating_add(APPROVED_LIFE)],
    )?;
    Ok(())
}

/// Ends an approval and erases its arguments. The hash stays.
fn close(connection: &Connection, id: &str, status: &str) -> Result<(), StoreError> {
    connection.execute(
        "UPDATE approvals SET status = ?2, arguments = NULL WHERE id = ?1",
        [id, status],
    )?;
    Ok(())
}

fn record(
    connection: &Connection,
    actor: Actor,
    action: &'static str,
    approval: &Approval,
) -> Result<(), StoreError> {
    let entry = Entry {
        actor,
        action,
        object_id: Some(approval.id.to_string()),
        args_hash: Some(*approval.hash.as_bytes()),
    };
    audit::append(connection, &entry)
}

const COLUMNS: &str = "id, project_id, instance_id, tool, arguments, effect, host, private, \
                       action_hash, created_at, expires_at";

/// Fails if the columns do not match the hash saved with the request.
fn read(row: &Row) -> rusqlite::Result<Approval> {
    let effect = match (row.get_ref(5)?.as_str()?, row.get::<_, Option<String>>(6)?) {
        ("inside", None) => Effect::Inside,
        ("change_outside", None) => Effect::ChangeOutside,
        ("send_out", Some(host)) => Effect::SendOut {
            host: Host::parse(&host).map_err(|error| invalid(6, error))?,
        },
        (effect, _) => return Err(invalid(5, format!("unknown effect {effect}"))),
    };
    let action = Action {
        project_id: read_id(row, 1)?,
        instance_id: read_id(row, 2)?,
        tool: row.get(3)?,
        arguments: row.get(4)?,
        effect,
    };
    let hash = action.hash();
    if row.get_ref(8)?.as_blob()? != hash.as_bytes() {
        return Err(invalid(8, "the action was changed"));
    }
    Ok(Approval {
        id: read_id(row, 0)?,
        action,
        private: row.get(7)?,
        hash,
        created_at: row.get(9)?,
        expires_at: row.get(10)?,
    })
}

fn read_id(row: &Row, index: usize) -> rusqlite::Result<Id> {
    let text = row.get_ref(index)?.as_str()?;
    text.parse().map_err(|error| invalid(index, error))
}

fn invalid(
    index: usize,
    error: impl Into<Box<dyn std::error::Error + Send + Sync>>,
) -> rusqlite::Error {
    rusqlite::Error::FromSqlConversionFailure(index, Type::Text, error.into())
}
