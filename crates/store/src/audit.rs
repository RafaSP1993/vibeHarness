//! Record of important actions. A chain of hashes shows if an entry was changed or removed.
//! Limit: whoever controls the file can rebuild the whole chain or cut its end.

use std::time::{SystemTime, UNIX_EPOCH};

use domain::hash_fields;
use rusqlite::{Connection, OptionalExtension, params};

use crate::{Millis, StoreError};

const FIRST_PREV_HASH: [u8; 32] = [0; 32];

/// Who caused an action.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Actor {
    User,
    Model,
    Harness,
}

/// Holds identifiers and hashes only, never content.
#[derive(Clone, Debug)]
pub struct Entry {
    pub actor: Actor,
    pub action: &'static str,
    pub object_id: Option<String>,
    pub args_hash: Option<[u8; 32]>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Integrity {
    Intact {
        entries: i64,
    },
    /// `seq` is the first entry that does not match.
    Broken {
        seq: i64,
    },
}

/// Adds an entry. Call it in the same `Store::write` as the change it records.
pub fn append(connection: &Connection, entry: &Entry) -> Result<(), StoreError> {
    let last = "SELECT seq, hash FROM audit_log ORDER BY seq DESC LIMIT 1";
    let (last_seq, prev_hash): (i64, Vec<u8>) = connection
        .query_row(last, [], |row| Ok((row.get(0)?, row.get(1)?)))
        .optional()?
        .unwrap_or((0, FIRST_PREV_HASH.to_vec()));
    let row = Row {
        seq: last_seq.saturating_add(1),
        time: now(),
        actor: entry.actor.as_str().into(),
        action: entry.action.into(),
        object_id: entry.object_id.clone().map(String::into_bytes),
        args_hash: entry.args_hash.map(Into::into),
        prev_hash,
    };
    connection.execute(
        "INSERT INTO audit_log
             (seq, time, actor, action, object_id, args_hash, prev_hash, hash)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
        params![
            row.seq,
            row.time,
            entry.actor.as_str(),
            entry.action,
            entry.object_id,
            row.args_hash,
            row.prev_hash,
            row.hash(),
        ],
    )?;
    Ok(())
}

/// The hash of the last entry, which covers all the earlier ones.
pub fn last_hash(connection: &Connection) -> Result<[u8; 32], StoreError> {
    let last = "SELECT hash FROM audit_log ORDER BY seq DESC LIMIT 1";
    let hash = connection
        .query_row(last, [], |row| row.get(0))
        .optional()?;
    Ok(hash.unwrap_or(FIRST_PREV_HASH))
}

/// Checks every entry against the one before it.
pub fn verify(connection: &Connection) -> Result<Integrity, StoreError> {
    let mut statement = connection.prepare(
        "SELECT seq, time, actor, action, object_id, args_hash, prev_hash, hash
         FROM audit_log ORDER BY seq",
    )?;
    let mut rows = statement.query([])?;
    let mut entries = 0;
    let mut last_hash = FIRST_PREV_HASH.to_vec();
    while let Some(columns) = rows.next()? {
        // As bytes, because a changed text may not be valid UTF-8.
        let bytes =
            |index| -> rusqlite::Result<Vec<u8>> { Ok(columns.get_ref(index)?.as_bytes()?.into()) };
        let row = Row {
            seq: columns.get(0)?,
            time: columns.get(1)?,
            actor: bytes(2)?,
            action: bytes(3)?,
            object_id: columns
                .get_ref(4)?
                .as_bytes_or_null()
                .map_err(rusqlite::Error::from)?
                .map(Into::into),
            args_hash: columns.get(5)?,
            prev_hash: columns.get(6)?,
        };
        let hash: Vec<u8> = columns.get(7)?;
        entries += 1;
        if row.seq != entries || row.prev_hash != last_hash || row.hash()[..] != hash[..] {
            return Ok(Integrity::Broken { seq: row.seq });
        }
        last_hash = hash;
    }
    Ok(Integrity::Intact { entries })
}

/// The columns that a hash covers.
struct Row {
    seq: i64,
    time: i64,
    actor: Vec<u8>,
    action: Vec<u8>,
    object_id: Option<Vec<u8>>,
    args_hash: Option<Vec<u8>>,
    prev_hash: Vec<u8>,
}

impl Row {
    fn hash(&self) -> [u8; 32] {
        // An empty value and no value must give different hashes.
        let present = [
            u8::from(self.object_id.is_some()),
            u8::from(self.args_hash.is_some()),
        ];
        hash_fields(&[
            &self.prev_hash,
            &self.seq.to_be_bytes(),
            &self.time.to_be_bytes(),
            &self.actor,
            &self.action,
            &present,
            self.object_id.as_deref().unwrap_or_default(),
            self.args_hash.as_deref().unwrap_or_default(),
        ])
    }
}

impl Actor {
    fn as_str(self) -> &'static str {
        match self {
            Actor::User => "user",
            Actor::Model => "model",
            Actor::Harness => "harness",
        }
    }
}

/// UTC milliseconds.
pub fn now() -> Millis {
    let since_1970 = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    i64::try_from(since_1970.as_millis()).unwrap_or(i64::MAX)
}
