//! Commands of the protected window that choose the models of this computer.

use std::sync::Arc;

use domain::{CallError, ErrorKind};
use providers::ollama::{IN_CLOUD, Ollama};
use serde::Serialize;
use store::LOCAL;
use tauri::State;
use ts_rs::TS;

use crate::chat::parse;
use crate::status::{AppError, Database};

/// In tokens. More of them need more memory.
const CONTEXTS: [u32; 5] = [8_192, 16_384, 32_768, 65_536, 131_072];

#[derive(Serialize, TS)]
#[ts(export)]
pub(crate) struct LocalModels {
    /// False if Ollama is closed or not installed. Then only the saved ones are listed.
    running: bool,
    models: Vec<LocalModel>,
}

#[derive(Serialize, TS)]
#[ts(export)]
pub(crate) struct LocalModel {
    name: String,
    /// Only if it is saved, and then it can be chosen in the conversations.
    id: Option<String>,
    #[ts(type = "number | null")]
    context: Option<u64>,
    /// The ones that it can have, in tokens. None if it cannot be used now.
    contexts: Vec<u32>,
}

#[tauri::command]
pub(crate) async fn local_models_list(
    database: State<'_, Database>,
    ollama: State<'_, Arc<Ollama>>,
) -> Result<LocalModels, AppError> {
    list(&database, &ollama).await
}

/// Lets the user choose an installed model, or changes its context.
#[tauri::command]
pub(crate) async fn local_models_save(
    database: State<'_, Database>,
    ollama: State<'_, Arc<Ollama>>,
    name: String,
    context: u32,
) -> Result<(), AppError> {
    save(&database, &ollama, &name, context).await
}

/// Takes it out of the app. Ollama keeps it.
#[tauri::command]
pub(crate) async fn local_models_remove(
    database: State<'_, Database>,
    id: String,
) -> Result<(), AppError> {
    let id = parse(&id, "id")?;
    let removed = database.store()?.disable_local_model(id).await;
    if removed.map_err(|error| database.failed(&error))? {
        Ok(())
    } else {
        Err(AppError::refused("not_found", &"the model is not saved"))
    }
}

async fn list(database: &Database, ollama: &Ollama) -> Result<LocalModels, AppError> {
    let saved = database.store()?.models().await;
    let saved = saved.map_err(|error| database.failed(&error))?;
    let mut models: Vec<_> = saved
        .into_iter()
        .filter(|model| model.provider == LOCAL)
        .map(|model| LocalModel {
            name: model.name,
            id: Some(model.id.to_string()),
            context: Some(model.context_window),
            contexts: Vec::new(),
        })
        .collect();
    let installed = ollama.installed().await;
    let running = installed.is_ok();
    for found in installed.unwrap_or_default() {
        let contexts = contexts(found.largest_context);
        match models.iter_mut().find(|model| model.name == found.name) {
            Some(model) => model.contexts = contexts,
            None => models.push(LocalModel {
                name: found.name,
                id: None,
                context: None,
                contexts,
            }),
        }
    }
    Ok(LocalModels { running, models })
}

async fn save(
    database: &Database,
    ollama: &Ollama,
    name: &str,
    context: u32,
) -> Result<(), AppError> {
    let store = database.store()?;
    let found = ollama.check(name).await.map_err(|error| refusal(&error))?;
    if !contexts(found.largest_context).contains(&context) {
        return Err(AppError::invalid("context"));
    }
    let saved = store.save_local_model(name, context).await;
    saved.map_err(|error| database.failed(&error))?;
    Ok(())
}

fn contexts(largest: u32) -> Vec<u32> {
    let fits = |context: &u32| *context <= largest;
    CONTEXTS.into_iter().filter(fits).collect()
}

fn refusal(error: &CallError) -> AppError {
    let code = match error.kind {
        ErrorKind::InvalidRequest if error.code.as_deref() == Some(IN_CLOUD) => {
            "local_model_in_cloud"
        }
        ErrorKind::InvalidRequest => "model_not_available",
        _ => "local_server_closed",
    };
    AppError::refused(code, error)
}

#[cfg(test)]
mod tests {
    use security::testing::{LocalServer, exit_to_local};
    use serde_json::{Value, json};
    use tauri::async_runtime::block_on;
    use tauri::{App, Manager, test::MockRuntime};

    use super::*;
    use crate::testing::{app, call};
    use crate::windows::{PROTECTED, Section, open_protected};

    fn answer(body: &Value) -> Vec<String> {
        let body = body.to_string();
        let length = body.len();
        vec![format!(
            "HTTP/1.1 200 X\r\ncontent-length: {length}\r\nconnection: close\r\n\r\n{body}"
        )]
    }

    /// Ollama with this model, and what it says of it.
    async fn ollama(name: &str, details: Value) -> Ollama {
        let tags = json!({ "models": [{ "name": name }] });
        let server = LocalServer::start(vec![
            ("/api/tags", answer(&tags)),
            ("/api/show", answer(&details)),
        ])
        .await;
        Ollama::new(Arc::new(exit_to_local(server.address)))
    }

    fn here(context: u32) -> Value {
        json!({ "model_info": { "general.architecture": "a", "a.context_length": context } })
    }

    fn list_of(app: &App<MockRuntime>, ollama: &Ollama) -> Value {
        let list = block_on(list(&app.state(), ollama)).unwrap();
        serde_json::to_value(list).unwrap()
    }

    #[test]
    fn an_installed_model_can_be_saved_and_taken_out() {
        let (app, _dir) = app();
        let ollama = block_on(ollama("qwen3:0.6b", here(40_960)));
        let contexts = json!([8_192, 16_384, 32_768]);
        let new =
            json!({ "name": "qwen3:0.6b", "id": null, "context": null, "contexts": contexts });
        let expected = json!({ "running": true, "models": [new] });
        assert_eq!(list_of(&app, &ollama), expected);

        block_on(save(&app.state(), &ollama, "qwen3:0.6b", 32_768)).unwrap();
        let listed = list_of(&app, &ollama);
        assert_eq!(listed["models"].as_array().unwrap().len(), 1);
        assert_eq!(listed["models"][0]["context"], 32_768);
        let id = listed["models"][0]["id"].clone();

        open_protected(app.handle(), Section::Providers).unwrap();
        let window = app.get_webview_window(PROTECTED).unwrap();
        // Ollama is closed here, and what is saved can still be seen.
        let shown = call(&window, "local_models_list", json!({})).unwrap();
        assert_eq!(shown["running"], false);
        let saved = json!([{ "name": "qwen3:0.6b", "id": id, "context": 32_768, "contexts": [] }]);
        assert_eq!(shown["models"], saved);
        let remove = || call(&window, "local_models_remove", json!({ "id": id }));
        assert!(remove().is_ok());
        assert_eq!(remove().unwrap_err()["code"], "not_found");
        assert_eq!(list_of(&app, &ollama), expected);
    }

    #[test]
    fn what_cannot_be_used_is_not_saved() {
        let (app, _dir) = app();
        let code = |ollama: &Ollama, name: &str, context| {
            let saved = block_on(save(&app.state(), ollama, name, context));
            saved.unwrap_err().code
        };
        let small = block_on(ollama("x", here(16_384)));
        for context in [0, 4_096, 16_383, 32_768, u32::MAX] {
            assert_eq!(code(&small, "x", context), "validation_failed", "{context}");
        }
        let cloud = json!({ "remote_host": "https://ollama.com", "model_info": here(16_384) });
        let cloud = block_on(ollama("x", cloud));
        assert_eq!(code(&cloud, "x", 8_192), "local_model_in_cloud");
        assert_eq!(code(&small, "x:cloud", 8_192), "local_model_in_cloud");
        let other = block_on(ollama("x", json!({ "capabilities": ["embedding"] })));
        assert_eq!(code(&other, "x", 8_192), "model_not_available");

        open_protected(app.handle(), Section::Providers).unwrap();
        let window = app.get_webview_window(PROTECTED).unwrap();
        let body = json!({ "name": "x", "context": 8_192 });
        let error = call(&window, "local_models_save", body).unwrap_err();
        assert_eq!(error["code"], "local_server_closed");
        let shown = call(&window, "local_models_list", json!({})).unwrap();
        assert_eq!(shown, json!({ "running": false, "models": [] }));
    }
}
