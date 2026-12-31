//! Commands of the protected window that choose where the messages of each project can go.

use serde::Serialize;
use store::{LOCAL, ProjectProviders};
use tauri::State;
use ts_rs::TS;

use crate::chat::parse;
use crate::projects::problem;
use crate::protected::known;
use crate::status::{AppError, Database};

#[derive(Serialize, TS)]
#[ts(export)]
pub(crate) struct AllowedInProject {
    project_id: String,
    /// The names of the providers.
    allowed: Vec<String>,
    /// The model that answers if the one of the conversation is down.
    fallback: Option<String>,
    /// Edits send the one that the user was seeing.
    version: u32,
    /// The ones that can be the fallback, if their provider is allowed.
    models: Vec<FallbackChoice>,
}

#[derive(Serialize, TS)]
#[ts(export)]
pub(crate) struct FallbackChoice {
    id: String,
    name: String,
    provider: String,
}

#[tauri::command]
pub(crate) async fn project_providers_get(
    database: State<'_, Database>,
    project_id: String,
) -> Result<AllowedInProject, AppError> {
    let project_id = parse(&project_id, "project_id")?;
    let found = database.store()?.project_providers(project_id).await;
    let found = found.map_err(|error| problem(&database, error))?;
    show(&database, found).await
}

/// Replaces the list and the fallback.
#[tauri::command]
pub(crate) async fn project_providers_save(
    database: State<'_, Database>,
    project_id: String,
    version: u32,
    allowed: Vec<String>,
    fallback: Option<String>,
) -> Result<AllowedInProject, AppError> {
    let new = ProjectProviders {
        project_id: parse(&project_id, "project_id")?,
        allowed: check(allowed)?,
        fallback: fallback.map(|id| parse(&id, "fallback")).transpose()?,
        version,
    };
    let saved = database.store()?.save_project_providers(new).await;
    let saved = saved.map_err(|error| problem(&database, error))?;
    show(&database, saved).await
}

/// The ones that a new project starts with.
#[tauri::command]
pub(crate) async fn default_providers_get(
    database: State<'_, Database>,
) -> Result<Vec<String>, AppError> {
    let allowed = database.store()?.default_providers().await;
    allowed.map_err(|error| database.failed(&error))
}

#[tauri::command]
pub(crate) async fn default_providers_save(
    database: State<'_, Database>,
    allowed: Vec<String>,
) -> Result<(), AppError> {
    let allowed = check(allowed)?;
    let saved = database.store()?.save_default_providers(allowed).await;
    saved.map_err(|error| database.failed(&error))
}

async fn show(database: &Database, found: ProjectProviders) -> Result<AllowedInProject, AppError> {
    let models = database.store()?.models().await;
    let models = models.map_err(|error| database.failed(&error))?;
    let choice = |model: store::Model| FallbackChoice {
        id: model.id.to_string(),
        name: model.shown_name,
        provider: model.provider,
    };
    Ok(AllowedInProject {
        project_id: found.project_id.to_string(),
        allowed: found.allowed,
        fallback: found.fallback.map(|id| id.to_string()),
        version: found.version,
        models: models.into_iter().map(choice).collect(),
    })
}

fn check(allowed: Vec<String>) -> Result<Vec<String>, AppError> {
    let valid = |name: &String| name == LOCAL || known(name).is_ok();
    if !allowed.iter().all(valid) {
        return Err(AppError::invalid("allowed"));
    }
    Ok(allowed)
}

#[cfg(test)]
mod tests {
    use domain::Id;
    use serde_json::{Value, json};
    use tauri::test::MockRuntime;
    use tauri::{App, Manager, WebviewWindow};

    use crate::testing::{PERSONAL, app, call, main, new_chat, send};
    use crate::windows::{PROTECTED, Section, open_protected};

    type Window = WebviewWindow<MockRuntime>;

    fn open(app: &App<MockRuntime>) -> Window {
        open_protected(app.handle(), Section::Keys).unwrap();
        app.get_webview_window(PROTECTED).unwrap()
    }

    fn get(window: &Window) -> Value {
        call(
            window,
            "project_providers_get",
            json!({ "projectId": PERSONAL }),
        )
        .unwrap()
    }

    fn save(
        window: &Window,
        version: &Value,
        allowed: Value,
        fallback: &Value,
    ) -> Result<Value, Value> {
        let body = json!({
            "projectId": PERSONAL, "version": version, "allowed": allowed, "fallback": fallback,
        });
        call(window, "project_providers_save", body)
    }

    fn code(answer: Result<Value, Value>) -> String {
        answer.unwrap_err()["code"].as_str().unwrap().into()
    }

    #[test]
    fn the_providers_of_a_project_are_saved() {
        let (app, _dir) = app();
        let window = open(&app);
        let first = get(&window);
        assert_eq!(first["allowed"], json!(["mistral"]));
        assert_eq!(first["fallback"], Value::Null);
        let model = &first["models"][1];
        assert_eq!(model["provider"], "mistral");

        let version = &first["version"];
        let list = json!(["openai", "mistral", "ollama"]);
        let saved = save(&window, version, list, &model["id"]).unwrap();
        assert_eq!(saved["allowed"], json!(["mistral", "ollama", "openai"]));
        assert_eq!(saved["fallback"], model["id"]);
        assert_eq!(get(&window), saved);

        // Another window was seeing the old one.
        let late = save(&window, version, json!([]), &Value::Null);
        assert_eq!(code(late), "version_conflict");
        assert_eq!(get(&window), saved);
    }

    #[test]
    fn wrong_values_change_nothing() {
        let (app, _dir) = app();
        let window = open(&app);
        let first = get(&window);
        let version = &first["version"];
        for list in [json!(["unknown"]), json!(["Mistral"]), json!([""])] {
            let answer = save(&window, version, list.clone(), &Value::Null);
            assert_eq!(code(answer), "validation_failed");
            let answer = call(
                &window,
                "default_providers_save",
                json!({ "allowed": list }),
            );
            assert_eq!(code(answer), "validation_failed");
        }
        let answer = save(&window, version, json!([]), &json!("x"));
        assert_eq!(code(answer), "validation_failed");
        let answer = save(&window, version, json!([]), &first["models"][0]["id"]);
        assert_eq!(code(answer), "fallback_not_allowed");
        let other = json!({ "projectId": Id::new().to_string() });
        assert_eq!(
            code(call(&window, "project_providers_get", other)),
            "not_found"
        );
        assert_eq!(get(&window), first);
    }

    #[test]
    fn a_new_project_starts_with_the_default_ones() {
        let (app, _dir) = app();
        let window = open(&app);
        let default = || call(&window, "default_providers_get", json!({})).unwrap();
        assert_eq!(default(), json!(["mistral"]));
        let body = json!({ "allowed": ["gemini"] });
        call(&window, "default_providers_save", body).unwrap();
        assert_eq!(default(), json!(["gemini"]));

        let id = Id::new().to_string();
        let body = json!({ "id": id, "name": "Other" });
        call(&main(&app), "projects_create", body).unwrap();
        let made = call(&window, "project_providers_get", json!({ "projectId": id })).unwrap();
        assert_eq!(made["allowed"], json!(["gemini"]));
        assert_eq!(get(&window)["allowed"], json!(["mistral"]));
    }

    #[test]
    fn nothing_is_sent_to_a_provider_that_is_not_allowed() {
        let (app, _dir) = app();
        let (window, guarded) = (main(&app), open(&app));
        let chat = new_chat(&window);
        let version = &get(&guarded)["version"];
        save(&guarded, version, json!(["openai"]), &Value::Null).unwrap();
        assert_eq!(code(send(&window, &chat, "Hola")), "provider_not_allowed");
        let page = call(&window, "messages_list", json!({ "instanceId": chat })).unwrap();
        assert_eq!(page["items"], json!([]));
    }
}
