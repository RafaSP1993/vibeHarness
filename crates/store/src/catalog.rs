//! The models that the app knows, and their prices.

use domain::{Id, Long, Prices, Rates};
use rusqlite::{Connection, Row, params};

use crate::budgets::read_cost;
use crate::conversations::read_id;
use crate::{Millis, Store, StoreError, audit};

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
