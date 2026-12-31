//! The providers that each project allows. Nothing of a project goes to any other.

use std::collections::HashMap;

use domain::Id;
use rusqlite::{Connection, OptionalExtension, params};

use crate::audit::{self, Actor, Entry};
use crate::projects::version;
use crate::{ProjectError, Store, StoreError};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProjectProviders {
    pub project_id: Id,
    /// Their names.
    pub allowed: Vec<String>,
    /// The model that answers if the one of the conversation is down.
    pub fallback: Option<Id>,
    /// The one of the project.
    pub version: u32,
}

/// All that is allowed in a database.
#[derive(Clone, Debug)]
pub struct AllowedProviders {
    default: Vec<String>,
    /// By project.
    projects: HashMap<String, Vec<String>>,
}

type Answer<T> = Result<Result<T, ProjectError>, StoreError>;

impl Store {
    pub async fn project_providers(
        &self,
        project_id: Id,
    ) -> Result<ProjectProviders, ProjectError> {
        self.read(move |connection| Ok(find(connection, project_id)?.ok_or(ProjectError::NotFound)))
            .await?
    }

    /// Replaces the list and the fallback. Without its provider, an old fallback is cleared.
    pub async fn save_project_providers(
        &self,
        new: ProjectProviders,
    ) -> Result<ProjectProviders, ProjectError> {
        self.write(move |connection| save(connection, new)).await?
    }

    /// The ones that a new project starts with.
    pub async fn default_providers(&self) -> Result<Vec<String>, StoreError> {
        self.read(default).await
    }

    pub async fn save_default_providers(&self, allowed: Vec<String>) -> Result<(), StoreError> {
        self.write(move |connection| {
            let allowed = known(connection, allowed)?;
            if allowed == default(connection)? {
                return Ok(());
            }
            set_default(connection, &allowed)?;
            record(connection, "default_providers_saved", allowed.join(","))
        })
        .await
    }

    pub async fn is_allowed(&self, project_id: Id, provider: &str) -> Result<bool, StoreError> {
        let provider = provider.to_owned();
        self.read(move |connection| {
            let sql = "SELECT 1 FROM project_providers
                       JOIN providers ON providers.id = provider_id
                       WHERE project_id = ?1 AND name = ?2";
            let mut statement = connection.prepare_cached(sql)?;
            Ok(statement.exists(params![project_id.to_string(), provider])?)
        })
        .await
    }

    pub async fn all_allowed(&self) -> Result<AllowedProviders, StoreError> {
        self.read(|connection| {
            let mut statement = connection.prepare("SELECT id FROM projects")?;
            let ids = statement.query_map([], |row| row.get::<_, String>(0))?;
            let mut projects = HashMap::new();
            for id in ids {
                let id = id?;
                let allowed = list(connection, &id)?;
                projects.insert(id, allowed);
            }
            let default = default(connection)?;
            Ok(AllowedProviders { default, projects })
        })
        .await
    }

    /// After going back to a copy: takes out what `now` does not allow. A project that is not in
    /// `now` keeps only the default ones.
    pub async fn restrict_allowed(&self, now: AllowedProviders) -> Result<(), StoreError> {
        let here = self.all_allowed().await?;
        self.write(move |connection| {
            set_default(connection, &now.default)?;
            for (project_id, mut allowed) in here.projects {
                let limit = now.projects.get(&project_id).unwrap_or(&now.default);
                allowed.retain(|name| limit.contains(name));
                set(connection, &project_id, &allowed)?;
            }
            connection.execute("UPDATE projects SET fallback_model_id = NULL", [])?;
            Ok(())
        })
        .await
    }
}

/// For a project that has just been created.
pub(crate) fn start_with_default(
    connection: &Connection,
    project_id: Id,
) -> Result<(), StoreError> {
    let sql = "INSERT INTO project_providers
               SELECT ?1, id FROM providers WHERE default_allowed = 1";
    connection.execute(sql, [project_id.to_string()])?;
    Ok(())
}

/// If the project of the conversation allows the provider of the model.
pub(crate) fn allows(
    connection: &Connection,
    instance_id: Id,
    model_id: Id,
) -> Result<bool, StoreError> {
    let sql = "SELECT 1 FROM instances
               JOIN project_providers USING (project_id)
               JOIN models USING (provider_id)
               WHERE instances.id = ?1 AND models.id = ?2";
    let mut statement = connection.prepare_cached(sql)?;
    Ok(statement.exists([instance_id.to_string(), model_id.to_string()])?)
}

fn find(connection: &Connection, project_id: Id) -> Result<Option<ProjectProviders>, StoreError> {
    let Some(version) = version(connection, project_id)? else {
        return Ok(None);
    };
    let id = project_id.to_string();
    let sql = "SELECT fallback_model_id FROM projects WHERE id = ?1";
    let fallback: Option<String> = connection.query_row(sql, [&id], |row| row.get(0))?;
    Ok(Some(ProjectProviders {
        project_id,
        allowed: list(connection, &id)?,
        // One that is not valid is none.
        fallback: fallback.and_then(|id| id.parse().ok()),
        version,
    }))
}

fn save(connection: &Connection, mut new: ProjectProviders) -> Answer<ProjectProviders> {
    let Some(before) = find(connection, new.project_id)? else {
        return Ok(Err(ProjectError::NotFound));
    };
    new.allowed = known(connection, new.allowed)?;
    if let Some(fallback) = new.fallback
        && !can_answer(connection, fallback, &new.allowed)?
    {
        if before.fallback != new.fallback {
            return Ok(Err(ProjectError::FallbackNotAllowed));
        }
        new.fallback = None;
    }
    if new.allowed == before.allowed && new.fallback == before.fallback {
        return Ok(Ok(before));
    }
    if new.version != before.version {
        return Ok(Err(ProjectError::VersionConflict));
    }
    let id = new.project_id.to_string();
    let fallback = new.fallback.map(|id| id.to_string());
    set(connection, &id, &new.allowed)?;
    connection.execute(
        "UPDATE projects SET fallback_model_id = ?2, version = version + 1 WHERE id = ?1",
        params![id, fallback],
    )?;
    let mut object = format!("{id} {}", new.allowed.join(","));
    if let Some(fallback) = fallback {
        object.push(' ');
        object.push_str(&fallback);
    }
    record(connection, "providers_saved", object)?;
    new.version = before.version.saturating_add(1);
    Ok(Ok(new))
}

/// If the model can be chosen and its provider is one of these.
fn can_answer(
    connection: &Connection,
    model_id: Id,
    allowed: &[String],
) -> Result<bool, StoreError> {
    let sql = "SELECT providers.name FROM models JOIN providers ON providers.id = provider_id
               WHERE models.id = ?1 AND enabled = 1";
    let provider = connection.query_row(sql, [model_id.to_string()], |row| row.get(0));
    let provider: Option<String> = provider.optional()?;
    Ok(provider.is_some_and(|name| allowed.contains(&name)))
}

/// In order and without repeating any. An error if the app does not know one.
fn known(connection: &Connection, mut names: Vec<String>) -> Result<Vec<String>, StoreError> {
    names.sort();
    names.dedup();
    let mut statement = connection.prepare_cached("SELECT 1 FROM providers WHERE name = ?1")?;
    for name in &names {
        if !statement.exists([name])? {
            return Err(StoreError::Invalid);
        }
    }
    Ok(names)
}

fn list(connection: &Connection, project_id: &str) -> Result<Vec<String>, StoreError> {
    let sql = "SELECT name FROM project_providers JOIN providers ON providers.id = provider_id
               WHERE project_id = ?1 ORDER BY name";
    let mut statement = connection.prepare_cached(sql)?;
    let rows = statement.query_map([project_id], |row| row.get(0))?;
    Ok(rows.collect::<Result<_, _>>()?)
}

fn set(connection: &Connection, project_id: &str, allowed: &[String]) -> Result<(), StoreError> {
    let sql = "DELETE FROM project_providers WHERE project_id = ?1";
    connection.execute(sql, [project_id])?;
    let sql = "INSERT INTO project_providers SELECT ?1, id FROM providers WHERE name = ?2";
    for name in allowed {
        connection.execute(sql, [project_id, name])?;
    }
    Ok(())
}

fn default(connection: &Connection) -> Result<Vec<String>, StoreError> {
    let sql = "SELECT name FROM providers WHERE default_allowed = 1 ORDER BY name";
    let mut statement = connection.prepare(sql)?;
    let rows = statement.query_map([], |row| row.get(0))?;
    Ok(rows.collect::<Result<_, _>>()?)
}

fn set_default(connection: &Connection, allowed: &[String]) -> Result<(), StoreError> {
    connection.execute("UPDATE providers SET default_allowed = 0", [])?;
    for name in allowed {
        let sql = "UPDATE providers SET default_allowed = 1 WHERE name = ?1";
        connection.execute(sql, [name])?;
    }
    Ok(())
}

fn record(connection: &Connection, action: &'static str, object: String) -> Result<(), StoreError> {
    let entry = Entry {
        actor: Actor::User,
        action,
        object_id: Some(object),
        args_hash: None,
    };
    audit::append(connection, &entry)
}
