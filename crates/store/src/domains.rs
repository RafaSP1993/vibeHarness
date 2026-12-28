//! Domains that a project may send private data to.

use domain::{Host, Id};
use rusqlite::{Connection, params};

use crate::audit::{self, Actor, Entry};
use crate::{Store, StoreError};

impl Store {
    pub async fn allowed_hosts(&self, project_id: Id) -> Result<Vec<Host>, StoreError> {
        self.read(move |connection| list(connection, project_id))
            .await
    }

    /// Replaces the whole list of the project.
    pub async fn save_allowed_hosts(
        &self,
        project_id: Id,
        hosts: Vec<Host>,
    ) -> Result<(), StoreError> {
        self.write(move |connection| save(connection, project_id, &hosts))
            .await
    }
}

pub(crate) fn allow(
    connection: &Connection,
    project_id: Id,
    host: &Host,
) -> Result<(), StoreError> {
    connection.execute(
        "INSERT INTO allowed_domains (project_id, host, created_at) VALUES (?1, ?2, ?3)
         ON CONFLICT DO NOTHING",
        params![project_id.to_string(), host.as_str(), audit::now()],
    )?;
    Ok(())
}

pub(crate) fn list(connection: &Connection, project_id: Id) -> Result<Vec<Host>, StoreError> {
    let sql = "SELECT host FROM allowed_domains WHERE project_id = ?1 ORDER BY host";
    let mut statement = connection.prepare(sql)?;
    let rows = statement.query_map([project_id.to_string()], |row| row.get::<_, String>(0))?;
    let mut hosts = Vec::new();
    for text in rows {
        // A name that is not valid allows nothing.
        hosts.extend(Host::parse(&text?).ok());
    }
    Ok(hosts)
}

fn save(connection: &Connection, project_id: Id, hosts: &[Host]) -> Result<(), StoreError> {
    connection.execute(
        "DELETE FROM allowed_domains WHERE project_id = ?1",
        [project_id.to_string()],
    )?;
    for host in hosts {
        allow(connection, project_id, host)?;
    }
    let entry = Entry {
        actor: Actor::User,
        action: "domains_saved",
        object_id: Some(project_id.to_string()),
        args_hash: None,
    };
    audit::append(connection, &entry)
}
