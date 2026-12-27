//! Requests that wait for the user. Each one allows one exact action, once.

use domain::{Action, ActionHash, Effect, Host, Id, Labels};
use rusqlite::types::Type;
use rusqlite::{Connection, OptionalExtension, Row, params};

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
    let saved = open(connection, id, "pending", now)?;
    if !saved.unchanged || saved.approval.hash != hash {
        return Err(ApprovalError::ActionChanged);
    }
    let approval = &saved.approval;
    let step = match choice {
        Choice::Deny => {
            close(connection, id, "denied")?;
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
    Ok(record(connection, Actor::User, step, approval)?)
}

fn consume(
    connection: &Connection,
    id: Id,
    hash: ActionHash,
    now: Millis,
) -> Result<(), ApprovalError> {
    let saved = open(connection, id, "approved", now)?;
    if !saved.unchanged || saved.approval.hash != hash {
        close(connection, id, "changed")?;
        record(
            connection,
            Actor::Harness,
            "approval_changed",
            &saved.approval,
        )?;
        return Err(ApprovalError::ActionChanged);
    }
    close(connection, id, "used")?;
    Ok(record(
        connection,
        Actor::Harness,
        "approval_used",
        &saved.approval,
    )?)
}

struct Saved {
    approval: Approval,
    /// The columns still match the hash saved with the request.
    unchanged: bool,
}

/// Returns the approval if it has this status and is still on time.
fn open(
    connection: &Connection,
    id: Id,
    expected: &str,
    now: Millis,
) -> Result<Saved, ApprovalError> {
    let status: Option<String> = connection
        .query_row(
            "SELECT status FROM approvals WHERE id = ?1",
            [id.to_string()],
            |row| row.get(0),
        )
        .optional()
        .map_err(StoreError::from)?;
    match status.as_deref() {
        None => return Err(ApprovalError::NotFound),
        Some("expired") => return Err(ApprovalError::Expired),
        Some(status) if status != expected => return Err(ApprovalError::NotPending),
        Some(_) => {}
    }
    let sql = format!("SELECT {COLUMNS} FROM approvals WHERE id = ?1");
    let saved = connection
        .query_row(&sql, [id.to_string()], read)
        .map_err(StoreError::from)?;
    if now >= saved.approval.expires_at {
        expire(connection, &saved.approval)?;
        return Err(ApprovalError::Expired);
    }
    Ok(saved)
}

fn pending(connection: &Connection) -> Result<Vec<Approval>, StoreError> {
    let sql = format!("SELECT {COLUMNS} FROM approvals WHERE status = 'pending' ORDER BY id");
    let mut statement = connection.prepare(&sql)?;
    let rows = statement.query_map([], |row| Ok(read(row)?.approval))?;
    Ok(rows.collect::<Result<_, _>>()?)
}

fn expire_old(connection: &Connection, now: Millis) -> Result<(), StoreError> {
    let sql = format!(
        "SELECT {COLUMNS} FROM approvals
         WHERE status IN ('pending', 'approved') AND expires_at <= ?1"
    );
    let mut statement = connection.prepare(&sql)?;
    let old: Vec<Saved> = statement
        .query_map([now], read)?
        .collect::<Result<_, _>>()?;
    old.iter()
        .try_for_each(|saved| expire(connection, &saved.approval))
}

fn expire(connection: &Connection, approval: &Approval) -> Result<(), StoreError> {
    close(connection, approval.id, "expired")?;
    record(connection, Actor::Harness, "approval_expired", approval)
}

fn approve(connection: &Connection, id: Id, now: Millis) -> Result<(), StoreError> {
    connection.execute(
        "UPDATE approvals SET status = 'approved', expires_at = ?2 WHERE id = ?1",
        params![id.to_string(), now.saturating_add(APPROVED_LIFE)],
    )?;
    Ok(())
}

/// Ends an approval and erases its arguments. The hash stays.
fn close(connection: &Connection, id: Id, status: &str) -> Result<(), StoreError> {
    connection.execute(
        "UPDATE approvals SET status = ?2, arguments = NULL WHERE id = ?1",
        [&id.to_string(), status],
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
        args_hash: Some(approval.hash),
    };
    audit::append(connection, &entry)
}

const COLUMNS: &str = "id, project_id, instance_id, tool, arguments, effect, host, private, \
                       action_hash, created_at, expires_at";

fn read(row: &Row) -> rusqlite::Result<Saved> {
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
    Ok(Saved {
        unchanged: row.get_ref(8)?.as_blob()? == hash.as_bytes(),
        approval: Approval {
            id: read_id(row, 0)?,
            action,
            private: row.get(7)?,
            hash,
            created_at: row.get(9)?,
            expires_at: row.get(10)?,
        },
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
