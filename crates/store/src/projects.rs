//! Projects and the versions of their instructions.

use std::fmt;

use domain::{Host, Id, hash_fields};
use rusqlite::{Connection, OptionalExtension, Row, params};

use crate::audit::{self, Actor, Entry};
use crate::conversations::read_id;
use crate::{Millis, Store, StoreError, allowed, domains};

/// In characters, as the user counts them.
const LONGEST_NAME: usize = 100;
const LONGEST_INSTRUCTIONS: usize = 16_000;

/// A project and the hosts it allows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Project {
    pub id: Id,
    pub name: String,
    /// Changes with the name.
    pub version: u32,
    pub allowed_hosts: Vec<Host>,
}

/// What the user wants in every conversation of a project. Version 0 is "none yet".
#[derive(Clone, Default, PartialEq, Eq)]
pub struct Instructions {
    pub version: u32,
    pub body: String,
    pub at: Millis,
}

/// Without the text, which may be private.
impl fmt::Debug for Instructions {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "Instructions(version {})", self.version)
    }
}

#[derive(Debug, thiserror::Error)]
pub enum ProjectError {
    #[error("the project does not exist")]
    NotFound,
    #[error("it was changed in another place")]
    VersionConflict,
    #[error("the text is too long")]
    TooLong,
    #[error("it is the only project")]
    LastProject,
    #[error("the name is empty")]
    EmptyName,
    #[error("the identifier is already used for something else")]
    Changed,
    #[error("the project does not allow the provider of the fallback")]
    FallbackNotAllowed,
    #[error(transparent)]
    Store(#[from] StoreError),
}

type Answer<T> = Result<Result<T, ProjectError>, StoreError>;

impl Store {
    /// Every project, from the oldest.
    pub async fn projects(&self) -> Result<Vec<Project>, StoreError> {
        self.read(projects).await
    }

    /// With an identifier that exists, returns the same project.
    pub async fn create_project(&self, id: Id, name: &str) -> Result<Project, ProjectError> {
        let name = check_name(name)?;
        self.write(move |connection| create(connection, id, &name))
            .await?
    }

    /// `version` is the one that the user was seeing.
    pub async fn rename_project(
        &self,
        id: Id,
        version: u32,
        name: &str,
    ) -> Result<Project, ProjectError> {
        let name = check_name(name)?;
        self.write(move |connection| rename(connection, id, version, &name))
            .await?
    }

    pub async fn instructions(&self, project_id: Id) -> Result<Instructions, ProjectError> {
        self.read(move |connection| {
            if project(connection, project_id)?.is_none() {
                return Ok(Err(ProjectError::NotFound));
            }
            Ok(Ok(instructions(connection, project_id)?))
        })
        .await?
    }

    /// Adds a version. The conversations use it from their next message.
    pub async fn save_instructions(
        &self,
        project_id: Id,
        version: u32,
        body: &str,
    ) -> Result<Instructions, ProjectError> {
        if body.chars().count() > LONGEST_INSTRUCTIONS {
            return Err(ProjectError::TooLong);
        }
        let body = body.to_owned();
        self.write(move |connection| save(connection, project_id, version, body))
            .await?
    }

    /// Every version, from the newest.
    pub async fn instructions_history(
        &self,
        project_id: Id,
    ) -> Result<Vec<Instructions>, StoreError> {
        self.read(move |connection| {
            let sql = format!("{INSTRUCTIONS} ORDER BY version DESC");
            let mut statement = connection.prepare_cached(&sql)?;
            let rows = statement.query_map([project_id.to_string()], read_instructions)?;
            Ok(rows.collect::<Result<_, _>>()?)
        })
        .await
    }
}

fn check_name(name: &str) -> Result<String, ProjectError> {
    match clean_name(name) {
        Some(name) if name.is_empty() => Err(ProjectError::EmptyName),
        Some(name) => Ok(name),
        None => Err(ProjectError::TooLong),
    }
}

/// A name in one line, or `None` if it is too long.
pub(crate) fn clean_name(name: &str) -> Option<String> {
    let words: Vec<_> = name.split_whitespace().collect();
    let name: String = words
        .join(" ")
        .chars()
        .filter(|c| !c.is_control())
        .collect();
    (name.chars().count() <= LONGEST_NAME).then_some(name)
}

const PROJECT: &str = "SELECT id, name, version FROM projects WHERE deleting = 0";

fn projects(connection: &Connection) -> Result<Vec<Project>, StoreError> {
    let mut statement = connection.prepare_cached(&format!("{PROJECT} ORDER BY id"))?;
    let mut rows = statement.query([])?;
    let mut projects = Vec::new();
    while let Some(row) = rows.next()? {
        // Without a valid id, nothing can belong to it.
        if let Ok(id) = read_id(row, 0) {
            projects.push(read_project(connection, id, row)?);
        }
    }
    Ok(projects)
}

fn project(connection: &Connection, id: Id) -> Result<Option<Project>, StoreError> {
    let mut statement = connection.prepare_cached(&format!("{PROJECT} AND id = ?1"))?;
    let mut rows = statement.query([id.to_string()])?;
    let row = rows.next()?;
    row.map(|row| read_project(connection, id, row)).transpose()
}

/// `None` if the project does not exist.
pub(crate) fn version(connection: &Connection, id: Id) -> Result<Option<u32>, StoreError> {
    Ok(project(connection, id)?.map(|project| project.version))
}

fn read_project(connection: &Connection, id: Id, row: &Row) -> Result<Project, StoreError> {
    Ok(Project {
        id,
        name: row.get(1)?,
        version: row.get(2)?,
        allowed_hosts: domains::list(connection, id)?,
    })
}

fn create(connection: &Connection, id: Id, name: &str) -> Answer<Project> {
    let sql = "INSERT INTO projects (id, name, created_at) VALUES (?1, ?2, ?3)
               ON CONFLICT DO NOTHING";
    let new = connection.execute(sql, params![id.to_string(), name, audit::now()])? == 1;
    let found = project(connection, id)?;
    if new {
        allowed::start_with_default(connection, id)?;
        record(connection, "project_created", id, None)?;
    }
    let same = found.filter(|project| new || project.name == name);
    Ok(same.ok_or(ProjectError::Changed))
}

fn rename(connection: &Connection, id: Id, version: u32, name: &str) -> Answer<Project> {
    let Some(before) = project(connection, id)? else {
        return Ok(Err(ProjectError::NotFound));
    };
    if before.name == name {
        return Ok(Ok(before));
    }
    if before.version != version {
        return Ok(Err(ProjectError::VersionConflict));
    }
    let sql = "UPDATE projects SET name = ?2, version = version + 1 WHERE id = ?1";
    connection.execute(sql, [&id.to_string(), name])?;
    Ok(project(connection, id)?.ok_or(ProjectError::NotFound))
}

const INSTRUCTIONS: &str = "SELECT version, body, created_at FROM instruction_versions
                            WHERE project_id = ?1";

fn read_instructions(row: &Row) -> rusqlite::Result<Instructions> {
    Ok(Instructions {
        version: row.get(0)?,
        body: row.get(1)?,
        at: row.get(2)?,
    })
}

/// The last version.
pub(crate) fn instructions(
    connection: &Connection,
    project_id: Id,
) -> Result<Instructions, StoreError> {
    let sql = format!("{INSTRUCTIONS} ORDER BY version DESC LIMIT 1");
    let mut statement = connection.prepare_cached(&sql)?;
    let last = statement.query_row([project_id.to_string()], read_instructions);
    Ok(last.optional()?.unwrap_or_default())
}

fn save(
    connection: &Connection,
    project_id: Id,
    version: u32,
    body: String,
) -> Answer<Instructions> {
    if project(connection, project_id)?.is_none() {
        return Ok(Err(ProjectError::NotFound));
    }
    let last = instructions(connection, project_id)?;
    if last.body == body {
        return Ok(Ok(last));
    }
    if last.version != version {
        return Ok(Err(ProjectError::VersionConflict));
    }
    let new = Instructions {
        version: version.saturating_add(1),
        body,
        at: audit::now(),
    };
    connection.execute(
        "INSERT INTO instruction_versions (project_id, version, body, created_at)
         VALUES (?1, ?2, ?3, ?4)",
        params![project_id.to_string(), new.version, new.body, new.at],
    )?;
    let hash = hash_fields(&[new.body.as_bytes()]);
    record(connection, "instructions_saved", project_id, Some(hash))?;
    Ok(Ok(new))
}

pub(crate) fn record(
    connection: &Connection,
    action: &'static str,
    id: Id,
    args_hash: Option<[u8; 32]>,
) -> Result<(), StoreError> {
    let entry = Entry {
        actor: Actor::User,
        action,
        object_id: Some(id.to_string()),
        args_hash,
    };
    audit::append(connection, &entry)
}
