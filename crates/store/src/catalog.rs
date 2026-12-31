//! The models that the app knows, and their prices.

use domain::{Id, Long, Prices, Rates};
use rusqlite::{Connection, Row, params};

use crate::audit::{self, Actor, Entry};
use crate::budgets::read_cost;
use crate::conversations::read_id;
use crate::{Millis, Store, StoreError};

/// The provider of the models that run on this computer.
pub const LOCAL: &str = "ollama";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Model {
    pub id: Id,
    pub provider: String,
    /// The one of the provider.
    pub name: String,
    pub shown_name: String,
    pub context_window: u64,
    /// Of a reply, with its reasoning.
    pub max_output: u32,
    /// `None` if it is not asked for.
    pub effort: Option<String>,
    pub price_id: Id,
    pub prices: Prices,
}

impl Store {
    /// The models that can be chosen, with their price of today. The first one is the default.
    pub async fn models(&self) -> Result<Vec<Model>, StoreError> {
        self.read(|connection| models(connection, None, audit::now()))
            .await
    }

    /// A model, also if it can no longer be chosen.
    pub async fn model(&self, id: Id) -> Result<Option<Model>, StoreError> {
        self.model_at(id, audit::now()).await
    }

    /// A model with its price of that moment.
    pub async fn model_at(&self, id: Id, at: Millis) -> Result<Option<Model>, StoreError> {
        self.read(move |connection| model(connection, id, at)).await
    }

    /// Lets the user choose a model of this computer, or changes its context.
    pub async fn save_local_model(&self, name: &str, context: u32) -> Result<Model, StoreError> {
        let name = name.to_owned();
        self.write(move |connection| {
            // The input needs most of the context.
            let sql = "INSERT INTO models
                           (id, provider_id, name, shown_name, context_window, enabled, max_output)
                       SELECT ?1, id, ?2, ?2, ?3, 1, ?4 FROM providers WHERE name = ?5
                       ON CONFLICT (provider_id, name) DO UPDATE SET
                           context_window = excluded.context_window,
                           max_output = excluded.max_output,
                           enabled = 1
                       RETURNING id";
            let values = params![Id::new().to_string(), name, context, context / 4, LOCAL];
            let mut statement = connection.prepare(sql)?;
            let mut rows = statement.query(values)?;
            let row = rows.next()?.ok_or(rusqlite::Error::QueryReturnedNoRows)?;
            let id = read_id(row, 0)?;
            drop(rows);
            let free = "INSERT INTO model_prices
                            (id, model_id, valid_from, input, cached, cache_write, output)
                        VALUES (?1, ?2, 0, 0, 0, 0, 0)
                        ON CONFLICT (model_id, valid_from) DO NOTHING";
            connection.execute(free, [Id::new().to_string(), id.to_string()])?;
            record(
                connection,
                "local_model_saved",
                format!("{id} {context} {name}"),
            )?;
            let saved = model(connection, id, audit::now())?;
            Ok(saved.ok_or(rusqlite::Error::QueryReturnedNoRows)?)
        })
        .await
    }

    /// Takes a model of this computer out of the lists, and says if it was there. Its
    /// conversations and its use stay.
    pub async fn disable_local_model(&self, id: Id) -> Result<bool, StoreError> {
        self.write(move |connection| {
            let sql = "UPDATE models SET enabled = 0
                       WHERE id = ?1 AND enabled = 1
                             AND provider_id = (SELECT id FROM providers WHERE name = ?2)";
            let id = id.to_string();
            if connection.execute(sql, [id.as_str(), LOCAL])? == 0 {
                return Ok(false);
            }
            let sql = "UPDATE projects SET fallback_model_id = NULL WHERE fallback_model_id = ?1";
            connection.execute(sql, [&id])?;
            record(connection, "local_model_removed", id)?;
            Ok(true)
        })
        .await
    }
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

pub(crate) fn model(
    connection: &Connection,
    id: Id,
    at: Millis,
) -> Result<Option<Model>, StoreError> {
    Ok(models(connection, Some(id), at)?.pop())
}

/// One model, or all that can be chosen.
fn models(connection: &Connection, only: Option<Id>, at: Millis) -> Result<Vec<Model>, StoreError> {
    let sql = "SELECT models.id, providers.name, models.name, shown_name, context_window,
                      max_output, effort, model_prices.id, input, cached, cache_write, output,
                      long_over, long_input, long_cached, long_cache_write, long_output
               FROM models
               JOIN providers ON providers.id = provider_id
               JOIN model_prices ON model_id = models.id
               WHERE iif(?2 IS NULL, enabled = 1, models.id = ?2) AND valid_from =
                   (SELECT max(valid_from) FROM model_prices
                    WHERE model_id = models.id AND valid_from <= ?1)
               ORDER BY models.id";
    let mut statement = connection.prepare_cached(sql)?;
    let mut rows = statement.query(params![at, only.map(|id| id.to_string())])?;
    let mut models = Vec::new();
    while let Some(row) = rows.next()? {
        let long: Option<u64> = row.get(12)?;
        let long = long.map(|over| {
            Ok::<_, StoreError>(Long {
                over,
                rates: rates(row, 13)?,
            })
        });
        models.push(Model {
            id: read_id(row, 0)?,
            provider: row.get(1)?,
            name: row.get(2)?,
            shown_name: row.get(3)?,
            context_window: row.get(4)?,
            max_output: row.get(5)?,
            effort: row.get(6)?,
            price_id: read_id(row, 7)?,
            prices: Prices {
                normal: rates(row, 8)?,
                long: long.transpose()?,
            },
        });
    }
    Ok(models)
}

/// The four columns from `first`.
fn rates(row: &Row, first: usize) -> rusqlite::Result<Rates> {
    Ok(Rates {
        input: read_cost(row, first)?,
        cached: read_cost(row, first + 1)?,
        cache_write: read_cost(row, first + 2)?,
        output: read_cost(row, first + 3)?,
    })
}
