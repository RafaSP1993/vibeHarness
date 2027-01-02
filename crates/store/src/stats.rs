//! What each model cost and how fast it was. Only numbers, never texts: it is the only query that
//! can cross projects.

use std::collections::BTreeMap;

use domain::{Id, Micros, Usage};
use rusqlite::{Connection, ToSql, named_params};

use crate::budgets::read_cost;
use crate::conversations::{read_id, read_usage};
use crate::{Store, StoreError};

/// The days are the ones of the computer, `2026-12-28`, and both are included.
#[derive(Clone, Debug)]
pub struct StatsFilter {
    /// `None` for all of them.
    pub project_id: Option<Id>,
    pub from: String,
    pub to: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ModelStats {
    pub model_id: Id,
    pub calls: u64,
    pub errors: u64,
    pub usage: Usage,
    pub cost: Micros,
    /// Some cost is not known, and it counts as the highest.
    pub has_maximum: bool,
    /// Only of the calls that were not deleted.
    pub first_token: Option<Times>,
    /// In tokens per second, after the first one. Only of the complete ones.
    pub speed: Option<u32>,
}

/// In milliseconds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Times {
    pub median: u32,
    /// Only 5 of each 100 were slower.
    pub slow: u32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DayCost {
    pub day: String,
    pub model_id: Id,
    pub cost: Micros,
}

impl Store {
    /// The models that were used, also in conversations that were deleted.
    pub async fn stats(&self, filter: StatsFilter) -> Result<Vec<ModelStats>, StoreError> {
        self.read(move |connection| stats(connection, &filter))
            .await
    }

    /// Only the days with some call.
    pub async fn daily_cost(&self, filter: StatsFilter) -> Result<Vec<DayCost>, StoreError> {
        self.read(move |connection| daily_cost(connection, &filter))
            .await
    }
}

/// The calls that the filter wants. The limits are times, so that the index is used.
const CALLS: &str = "FROM model_calls
    WHERE started_at >= unixepoch(:from, 'utc') * 1000
        AND started_at < unixepoch(:to, '+1 day', 'utc') * 1000
        AND (:project IS NULL OR turn_id IN
            (SELECT turns.id FROM turns JOIN instances ON instances.id = instance_id
             WHERE project_id = :project))";
/// The totals of the ones that were deleted.
const HISTORY: &str = "FROM usage_history
    WHERE day BETWEEN :from AND :to AND (:project IS NULL OR project_id = :project)";

fn stats(connection: &Connection, filter: &StatsFilter) -> Result<Vec<ModelStats>, StoreError> {
    check(connection, filter)?;
    let project = filter.project_id.map(|id| id.to_string());
    let values = values(filter, &project);
    let sql = format!(
        "SELECT model_id, sum(calls), sum(errors), sum(input), sum(cache_read), sum(cache_write),
                sum(output), sum(reasoning), sum(cost), max(has_maximum)
         FROM (SELECT model_id, count(*) AS calls, sum(status = 'failed') AS errors,
                      sum(ifnull(input_uncached, 0)) AS input,
                      sum(ifnull(cache_read, 0)) AS cache_read,
                      sum(ifnull(cache_write, 0)) AS cache_write,
                      sum(ifnull(output, 0)) AS output, sum(ifnull(reasoning, 0)) AS reasoning,
                      sum(cost) AS cost, max(cost_is_maximum) AS has_maximum
               {CALLS} GROUP BY model_id
               UNION ALL
               SELECT model_id, calls, errors, input_uncached, cache_read, cache_write, output,
                      reasoning, cost, has_maximum
               {HISTORY})
         GROUP BY model_id ORDER BY model_id"
    );
    let mut statement = connection.prepare_cached(&sql)?;
    let mut rows = statement.query(&values[..])?;
    let mut speeds = speeds(connection, &values)?;
    let mut all = Vec::new();
    while let Some(row) = rows.next()? {
        let model_id = read_id(row, 0)?;
        let speed = speeds.remove(&model_id.to_string()).unwrap_or_default();
        all.push(ModelStats {
            model_id,
            calls: row.get(1)?,
            errors: row.get(2)?,
            usage: read_usage(row, 3)?,
            cost: read_cost(row, 8)?,
            has_maximum: row.get(9)?,
            speed: speed.speed(),
            first_token: speed.first_token(),
        });
    }
    Ok(all)
}

/// What is needed to know how fast a model is.
#[derive(Default)]
struct Speed {
    first_tokens: Vec<u32>,
    output: u64,
    /// In milliseconds.
    writing: u64,
}

impl Speed {
    fn speed(&self) -> Option<u32> {
        let speed = self.output.saturating_mul(1000).checked_div(self.writing)?;
        (speed > 0).then(|| u32::try_from(speed).unwrap_or(u32::MAX))
    }

    fn first_token(mut self) -> Option<Times> {
        self.first_tokens.sort_unstable();
        // The first one that is not below that part of them.
        let at = |percent: usize| {
            let place = (self.first_tokens.len() * percent).div_ceil(100);
            self.first_tokens.get(place.checked_sub(1)?).copied()
        };
        Some(Times {
            median: at(50)?,
            slow: at(95)?,
        })
    }
}

/// By model. A clock that went back gives no time.
fn speeds(
    connection: &Connection,
    values: &[(&str, &dyn ToSql)],
) -> Result<BTreeMap<String, Speed>, StoreError> {
    let sql = format!(
        "SELECT model_id, first_token_at - started_at,
                iif(status = 'completed' AND finished_at > first_token_at AND output IS NOT NULL,
                    finished_at - first_token_at, 0),
                -- The clock starts after the reasoning that was not shown.
                max(0, ifnull(output, 0) - iif(EXISTS
                    (SELECT 1 FROM messages JOIN parts ON message_id = messages.id
                     WHERE model_call_id = model_calls.id AND type = 'reasoning' AND body <> ''),
                    0, ifnull(reasoning, 0)))
         {CALLS} AND first_token_at >= started_at"
    );
    let mut statement = connection.prepare_cached(&sql)?;
    let mut rows = statement.query(values)?;
    let mut speeds = BTreeMap::<String, Speed>::new();
    while let Some(row) = rows.next()? {
        let model = row.get_ref(0)?.as_str().map_err(rusqlite::Error::from)?;
        if !speeds.contains_key(model) {
            speeds.insert(model.into(), Speed::default());
        }
        let Some(speed) = speeds.get_mut(model) else {
            continue;
        };
        let wait: u64 = row.get(1)?;
        speed
            .first_tokens
            .push(u32::try_from(wait).unwrap_or(u32::MAX));
        let writing: u64 = row.get(2)?;
        if writing > 0 {
            speed.writing = speed.writing.saturating_add(writing);
            speed.output = speed.output.saturating_add(row.get(3)?);
        }
    }
    Ok(speeds)
}

fn daily_cost(connection: &Connection, filter: &StatsFilter) -> Result<Vec<DayCost>, StoreError> {
    check(connection, filter)?;
    let project = filter.project_id.map(|id| id.to_string());
    let sql = format!(
        "SELECT day, model_id, sum(cost)
         FROM (SELECT date(started_at / 1000, 'unixepoch', 'localtime') AS day, model_id, cost
               {CALLS}
               UNION ALL
               SELECT day, model_id, cost {HISTORY})
         GROUP BY day, model_id ORDER BY day, model_id"
    );
    let mut statement = connection.prepare_cached(&sql)?;
    let mut rows = statement.query(&values(filter, &project)[..])?;
    let mut days = Vec::new();
    while let Some(row) = rows.next()? {
        days.push(DayCost {
            day: row.get(0)?,
            model_id: read_id(row, 1)?,
            cost: read_cost(row, 2)?,
        });
    }
    Ok(days)
}

fn values<'a>(
    filter: &'a StatsFilter,
    project: &'a Option<String>,
) -> [(&'static str, &'a dyn ToSql); 3] {
    [
        (":from", &filter.from),
        (":to", &filter.to),
        (":project", project),
    ]
}

/// SQLite also accepts other texts as days, such as `now`.
fn check(connection: &Connection, filter: &StatsFilter) -> Result<(), StoreError> {
    let sql = "SELECT ifnull(date(:from, '+0 days') = :from AND date(:to, '+0 days') = :to, 0)";
    let valid = connection.query_row(
        sql,
        named_params! { ":from": filter.from, ":to": filter.to },
        |row| row.get(0),
    )?;
    if valid {
        Ok(())
    } else {
        Err(StoreError::Invalid)
    }
}
