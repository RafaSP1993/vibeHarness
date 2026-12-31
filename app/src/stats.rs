//! What was spent and how fast each model was. Only numbers, never texts.

use std::collections::HashMap;

use domain::{Id, Usage};
use serde::Serialize;
use store::{LOCAL, ModelStats, StatsFilter, StoreError, Times};
use tauri::State;
use ts_rs::TS;

use crate::chat::parse;
use crate::status::{AppError, Database};

#[derive(Serialize, TS)]
#[ts(export)]
pub(crate) struct Statistics {
    /// Only the ones that were used.
    models: Vec<ModelUse>,
    /// Only the days with some call.
    days: Vec<DayUse>,
}

#[derive(Serialize, TS)]
#[ts(export)]
pub(crate) struct ModelUse {
    id: String,
    name: String,
    provider: String,
    /// It runs on this computer and costs nothing.
    local: bool,
    #[ts(type = "number")]
    calls: u64,
    #[ts(type = "number")]
    errors: u64,
    /// With the cached ones.
    #[ts(type = "number")]
    input_tokens: u64,
    /// Read from the cache of the provider.
    #[ts(type = "number")]
    cached_tokens: u64,
    #[ts(type = "number")]
    output_tokens: u64,
    /// Millionths of a US dollar.
    #[ts(type = "number")]
    cost: i64,
    cost_is_maximum: bool,
    /// Milliseconds until the first word. `null` if it is not known.
    first_word: Option<FirstWord>,
    /// Tokens per second. `null` if it is not known.
    speed: Option<u32>,
}

#[derive(Serialize, TS)]
#[ts(export)]
pub(crate) struct FirstWord {
    median: u32,
    /// Only 5 of each 100 were slower.
    slow: u32,
}

#[derive(Serialize, TS)]
#[ts(export)]
pub(crate) struct DayUse {
    /// `2026-12-28`, of this computer.
    day: String,
    model_id: String,
    #[ts(type = "number")]
    cost: i64,
}

/// Between two days, both included. Without a project, of all of them.
#[tauri::command]
pub(crate) async fn stats_query(
    database: State<'_, Database>,
    project_id: Option<String>,
    from: String,
    to: String,
) -> Result<Statistics, AppError> {
    let project_id = project_id.map(|id| parse(&id, "project_id")).transpose()?;
    let filter = StatsFilter {
        project_id,
        from,
        to,
    };
    let failed = |error| match error {
        StoreError::Invalid => AppError::invalid("days"),
        error => database.failed(&error),
    };
    let store = database.store()?;
    let used = store.stats(filter.clone()).await.map_err(failed)?;
    let days = store.daily_cost(filter).await.map_err(failed)?;
    let mut names = HashMap::new();
    for one in &used {
        // Also the ones that can no longer be chosen.
        if let Some(model) = store.model(one.model_id).await.map_err(failed)? {
            names.insert(one.model_id, (model.shown_name, model.provider));
        }
    }
    let show = |one: ModelStats| ModelUse::new(&one, names.remove(&one.model_id));
    Ok(Statistics {
        models: used.into_iter().map(show).collect(),
        days: (days.into_iter())
            .map(|one| DayUse {
                day: one.day,
                model_id: one.model_id.to_string(),
                cost: one.cost.get(),
            })
            .collect(),
    })
}

impl ModelUse {
    fn new(one: &ModelStats, found: Option<(String, String)>) -> Self {
        let id: Id = one.model_id;
        let (name, provider) = found.unwrap_or_else(|| (id.to_string(), String::new()));
        let Usage {
            input_uncached,
            cache_read,
            cache_write,
            output,
            ..
        } = one.usage;
        let cached_tokens = cache_read.unwrap_or(0);
        let input = input_uncached.unwrap_or(0).saturating_add(cached_tokens);
        Self {
            id: id.to_string(),
            name,
            local: provider == LOCAL,
            provider,
            calls: one.calls,
            errors: one.errors,
            input_tokens: input.saturating_add(cache_write.unwrap_or(0)),
            cached_tokens,
            output_tokens: output.unwrap_or(0),
            cost: one.cost.get(),
            cost_is_maximum: one.has_maximum,
            first_word: one
                .first_token
                .map(|Times { median, slow }| FirstWord { median, slow }),
            speed: one.speed,
        }
    }
}

#[cfg(test)]
mod tests {
    use std::thread::sleep;
    use std::time::Duration;

    use domain::Id;
    use serde_json::{Value, json};

    use crate::testing::{PERSONAL, app, call, main, new_chat, send};

    fn wide(project: Value) -> Value {
        json!({ "projectId": project, "from": "2000-01-01", "to": "2100-01-01" })
    }

    #[test]
    fn a_reply_is_in_the_numbers() {
        let (app, _dir) = app();
        let window = main(&app);
        let query = |project| call(&window, "stats_query", wide(project)).unwrap();
        assert_eq!(query(Value::Null), json!({ "models": [], "days": [] }));

        let chat = new_chat(&window);
        send(&window, &chat, "INVENTED-TEXT").unwrap();
        let ended = || {
            let body = json!({ "instanceId": chat });
            let page = call(&window, "messages_list", body).unwrap();
            page["items"][1]["turn_status"] == "completed"
        };
        assert!((0..1_000).any(|_| {
            sleep(Duration::from_millis(10));
            ended()
        }));

        let all = query(Value::Null);
        let model = &all["models"][0];
        assert_eq!(
            (&model["name"], &model["provider"], &model["local"]),
            (&json!("Mistral Large 4"), &json!("mistral"), &json!(false))
        );
        assert_eq!((&model["calls"], &model["errors"]), (&json!(1), &json!(0)));
        assert_eq!(
            (&model["input_tokens"], &model["output_tokens"]),
            (&json!(100), &json!(50))
        );
        assert_eq!(all["days"][0]["cost"], model["cost"]);
        assert_eq!(all["days"][0]["model_id"], model["id"]);
        assert!(!all.to_string().contains("INVENTED-TEXT"));

        assert_eq!(query(json!(PERSONAL)), all);
        let other = query(json!(Id::new().to_string()));
        assert_eq!(other, json!({ "models": [], "days": [] }));
    }

    #[test]
    fn wrong_filters_are_refused() {
        let (app, _dir) = app();
        let window = main(&app);
        for (project, from, to) in [
            (json!("x"), "2026-12-01", "2026-12-31"),
            (Value::Null, "2026-02-30", "2026-12-31"),
            (Value::Null, "2026-12-01", "now"),
        ] {
            let body = json!({ "projectId": project, "from": from, "to": to });
            let error = call(&window, "stats_query", body).unwrap_err();
            assert_eq!(error["code"], "validation_failed", "{from} {to}");
        }
    }
}
