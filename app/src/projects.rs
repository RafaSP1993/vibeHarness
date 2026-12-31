//! Commands of the projects, their instructions and their conversations.

use serde::Serialize;
use store::{Found, Instructions, Project, ProjectError};
use tauri::{Runtime, State, WebviewWindow};
use ts_rs::TS;

use crate::chat::{Chat, Conversation, not_sent, parse, refusal};
use crate::question::{Asking, Question, ask};
use crate::status::{AppError, Database};

/// Letters of a name inside a question.
const SHOWN: usize = 60;

#[derive(Serialize, TS)]
#[ts(export)]
pub(crate) struct ProjectInfo {
    id: String,
    name: String,
    /// Edits send the one that the user was seeing.
    version: u32,
}

impl From<Project> for ProjectInfo {
    fn from(project: Project) -> Self {
        Self {
            id: project.id.to_string(),
            name: project.name,
            version: project.version,
        }
    }
}

#[derive(Serialize, TS)]
#[ts(export)]
pub(crate) struct InstructionsVersion {
    /// 0 if there are none yet.
    version: u32,
    body: String,
    #[ts(type = "number")]
    at: i64,
}

impl From<Instructions> for InstructionsVersion {
    fn from(instructions: Instructions) -> Self {
        Self {
            version: instructions.version,
            body: instructions.body,
            at: instructions.at,
        }
    }
}

#[derive(Serialize, TS)]
#[ts(export)]
pub(crate) struct FoundConversation {
    conversation: Conversation,
    /// `null` if the words are in the title.
    excerpt: Option<Vec<FoundPiece>>,
}

#[derive(Serialize, TS)]
#[ts(export)]
pub(crate) struct FoundPiece {
    text: String,
    marked: bool,
}

#[tauri::command]
pub(crate) async fn projects_list(
    database: State<'_, Database>,
) -> Result<Vec<ProjectInfo>, AppError> {
    let projects = database.store()?.projects().await;
    let projects = projects.map_err(|error| database.failed(&error))?;
    Ok(projects.into_iter().map(Into::into).collect())
}

/// The window chooses the identifier, so that trying again does not create two.
#[tauri::command]
pub(crate) async fn projects_create(
    database: State<'_, Database>,
    id: String,
    name: String,
) -> Result<ProjectInfo, AppError> {
    let created = database.store()?.create_project(parse(&id, "id")?, &name);
    let created = created.await.map_err(|error| problem(&database, error))?;
    Ok(created.into())
}

#[tauri::command]
pub(crate) async fn projects_update(
    database: State<'_, Database>,
    id: String,
    version: u32,
    name: String,
) -> Result<ProjectInfo, AppError> {
    let id = parse(&id, "id")?;
    let renamed = database.store()?.rename_project(id, version, &name).await;
    Ok(renamed.map_err(|error| problem(&database, error))?.into())
}

/// `false` if the user says no to the question of the core.
#[tauri::command]
pub(crate) async fn projects_delete<R: Runtime>(
    window: WebviewWindow<R>,
    asking: State<'_, Asking>,
    database: State<'_, Database>,
    chat: State<'_, Chat>,
    id: String,
) -> Result<bool, AppError> {
    let id = parse(&id, "id")?;
    let projects = database.store()?.projects().await;
    let projects = projects.map_err(|error| database.failed(&error))?;
    let last = projects.len() == 1;
    let found = projects.into_iter().find(|project| project.id == id);
    let found = found.ok_or_else(|| problem(&database, ProjectError::NotFound))?;
    if last {
        return Err(problem(&database, ProjectError::LastProject));
    }
    let question = Question {
        title: "vibeHarness: borrar un proyecto".into(),
        text: format!(
            "¿Borrar el proyecto «{}»?\n\n\
             Se borran también todas sus conversaciones y sus instrucciones.\n\n\
             Las copias de seguridad lo conservan hasta 35 días.",
            shown(&found.name)
        ),
        no: "No borrar",
        yes: "Borrar proyecto",
    };
    if !ask(window, &asking, question).await? {
        return Ok(false);
    }
    let deleted = chat.engine(&database)?.delete_project(id).await;
    deleted.map_err(|error| problem(&database, error))?;
    Ok(true)
}

#[tauri::command]
pub(crate) async fn instructions_get(
    database: State<'_, Database>,
    project_id: String,
) -> Result<InstructionsVersion, AppError> {
    let project_id = parse(&project_id, "project_id")?;
    let found = database.store()?.instructions(project_id).await;
    Ok(found.map_err(|error| problem(&database, error))?.into())
}

/// The conversations use them from their next message.
#[tauri::command]
pub(crate) async fn instructions_save(
    database: State<'_, Database>,
    project_id: String,
    version: u32,
    body: String,
) -> Result<InstructionsVersion, AppError> {
    let project_id = parse(&project_id, "project_id")?;
    let saved = database
        .store()?
        .save_instructions(project_id, version, &body);
    let saved = saved.await.map_err(|error| problem(&database, error))?;
    Ok(saved.into())
}

/// Every version, from the newest.
#[tauri::command]
pub(crate) async fn instructions_history(
    database: State<'_, Database>,
    project_id: String,
) -> Result<Vec<InstructionsVersion>, AppError> {
    let project_id = parse(&project_id, "project_id")?;
    let history = database.store()?.instructions_history(project_id).await;
    let history = history.map_err(|error| database.failed(&error))?;
    Ok(history.into_iter().map(Into::into).collect())
}

/// Changes the title.
#[tauri::command]
pub(crate) async fn instances_update(
    database: State<'_, Database>,
    chat: State<'_, Chat>,
    id: String,
    version: u32,
    title: String,
) -> Result<Conversation, AppError> {
    let id = parse(&id, "id")?;
    let renamed = database.store()?.rename_instance(id, version, &title).await;
    let renamed = renamed.map_err(|error| refusal(&database, error))?;
    Ok(chat.show(&renamed))
}

/// `false` if the user says no to the question of the core.
#[tauri::command]
pub(crate) async fn instances_delete<R: Runtime>(
    window: WebviewWindow<R>,
    asking: State<'_, Asking>,
    database: State<'_, Database>,
    chat: State<'_, Chat>,
    id: String,
) -> Result<bool, AppError> {
    let id = parse(&id, "id")?;
    let found = database.store()?.instance(id).await;
    let found = found.map_err(|error| database.failed(&error))?;
    let found = found.ok_or_else(|| AppError::refused("not_found", &"conversation"))?;
    let question = Question {
        title: "vibeHarness: borrar una conversación".into(),
        text: format!(
            "¿Borrar la conversación «{}»?\n\n\
             Las copias de seguridad la conservan hasta 35 días.",
            shown(&found.title)
        ),
        no: "No borrar",
        yes: "Borrar conversación",
    };
    if !ask(window, &asking, question).await? {
        return Ok(false);
    }
    let deleted = chat.engine(&database)?.delete_instance(id).await;
    deleted.map_err(|error| not_sent(&database, error))?;
    Ok(true)
}

#[tauri::command]
pub(crate) async fn instances_search(
    database: State<'_, Database>,
    chat: State<'_, Chat>,
    project_id: String,
    words: String,
) -> Result<Vec<FoundConversation>, AppError> {
    let project_id = parse(&project_id, "project_id")?;
    let found = database.store()?.search(project_id, &words).await;
    let found = found.map_err(|error| database.failed(&error))?;
    let show = |found: Found| FoundConversation {
        conversation: chat.show(&found.instance),
        excerpt: found.excerpt.map(|pieces| {
            let piece = |piece: store::Piece| FoundPiece {
                text: piece.text,
                marked: piece.marked,
            };
            pieces.into_iter().map(piece).collect()
        }),
    };
    Ok(found.into_iter().map(show).collect())
}

/// A name that cannot change the look of a question: short, in one line and without marks that
/// turn the text around.
fn shown(name: &str) -> String {
    let turns = |letter| {
        matches!(letter, '\u{200e}' | '\u{200f}' | '\u{61c}' | '\u{202a}'..='\u{202e}'
            | '\u{2028}' | '\u{2029}' | '\u{2066}'..='\u{2069}')
    };
    let clean: String = name
        .chars()
        .map(|letter| if letter.is_whitespace() { ' ' } else { letter })
        .filter(|letter| !letter.is_control() && !turns(*letter))
        .collect();
    match clean.char_indices().nth(SHOWN) {
        Some((end, _)) => format!("{}…", &clean[..end]),
        None if clean.trim().is_empty() => "sin título".into(),
        None => clean,
    }
}

pub(crate) fn problem(database: &Database, error: ProjectError) -> AppError {
    let code = match &error {
        ProjectError::NotFound => "not_found",
        ProjectError::VersionConflict => "version_conflict",
        ProjectError::LastProject => "last_project",
        ProjectError::FallbackNotAllowed => "fallback_not_allowed",
        ProjectError::TooLong => "text_too_long",
        ProjectError::EmptyName => return AppError::invalid("name"),
        ProjectError::Changed => return AppError::invalid("id"),
        ProjectError::Store(error) => return database.failed(error),
    };
    AppError::refused(code, &error)
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::Ordering;

    use domain::Id;
    use serde_json::{Value, json};
    use tauri::{App, Manager, WebviewWindow, test::MockRuntime};

    use super::{Asking, shown};
    use crate::testing::{app, call};
    use crate::windows::MAIN;

    type Window = WebviewWindow<MockRuntime>;

    fn main(app: &App<MockRuntime>) -> Window {
        app.get_webview_window(MAIN).unwrap()
    }

    fn code(answer: Result<Value, Value>) -> String {
        answer.unwrap_err()["code"].as_str().unwrap().into()
    }

    fn id() -> String {
        Id::new().to_string()
    }

    fn new_project(window: &Window, name: &str) -> String {
        let body = json!({ "id": id(), "name": name });
        let made = call(window, "projects_create", body).unwrap();
        assert_eq!((&made["name"], &made["version"]), (&json!(name), &json!(1)));
        made["id"].as_str().unwrap().into()
    }

    fn new_chat(window: &Window, project: &str) -> String {
        let models = call(window, "models_list", json!({ "projectId": project })).unwrap();
        let body = json!({ "id": id(), "projectId": project, "modelId": models[0]["id"] });
        let made = call(window, "instances_create", body).unwrap();
        assert_eq!(made["project_id"], project);
        made["id"].as_str().unwrap().into()
    }

    fn names(window: &Window) -> Vec<Value> {
        let list = call(window, "projects_list", json!({})).unwrap();
        let list = list.as_array().unwrap().iter();
        list.map(|project| project["name"].clone()).collect()
    }

    #[test]
    fn projects_are_created_renamed_and_deleted() {
        let (app, _dir) = app();
        let window = main(&app);
        let project = new_project(&window, "Trabajo");
        assert_eq!(names(&window), ["Personal", "Trabajo"]);
        let body = |version, name| json!({ "id": project, "version": version, "name": name });
        let renamed = call(&window, "projects_update", body(1, "Casa")).unwrap();
        assert_eq!(renamed["version"], 2);
        for (body, expected) in [
            (body(1, "x"), "version_conflict"),
            (body(2, " "), "validation_failed"),
            (body(2, &"x".repeat(101)), "text_too_long"),
            (
                json!({ "id": "x", "version": 1, "name": "x" }),
                "validation_failed",
            ),
            (
                json!({ "id": id(), "version": 1, "name": "x" }),
                "not_found",
            ),
        ] {
            assert_eq!(code(call(&window, "projects_update", body)), expected);
        }
        let chat = new_chat(&window, &project);
        let delete = |id: &str| call(&window, "projects_delete", json!({ "id": id }));
        assert_eq!(delete(&project), Ok(json!(true)));
        assert_eq!(names(&window), ["Personal"]);
        let list = json!({ "projectId": project });
        let list = call(&window, "instances_list", list).unwrap();
        assert_eq!(list["items"], json!([]));
        assert_eq!(code(delete(&project)), "not_found");
        let last = call(&window, "projects_list", json!({})).unwrap();
        assert_eq!(
            code(delete(last[0]["id"].as_str().unwrap())),
            "last_project"
        );
        let body = json!({ "id": chat, "version": 1, "title": "x" });
        assert_eq!(code(call(&window, "instances_update", body)), "not_found");
    }

    #[test]
    fn instructions_have_versions() {
        let (app, _dir) = app();
        let window = main(&app);
        let project = new_project(&window, "Trabajo");
        let ask = |command| call(&window, command, json!({ "projectId": project })).unwrap();
        assert_eq!(ask("instructions_get")["version"], 0);
        let save = |version, text: &str| {
            let body = json!({ "projectId": project, "version": version, "body": text });
            call(&window, "instructions_save", body)
        };
        save(0, "one").unwrap();
        assert_eq!(save(1, "two").unwrap()["version"], 2);
        assert_eq!(code(save(1, "three")), "version_conflict");
        let secret = save(2, &"SECRET".repeat(3_000)).unwrap_err();
        assert_eq!(secret["code"], "text_too_long");
        assert!(!secret.to_string().contains("SECRET"));
        assert_eq!(ask("instructions_get")["body"], "two");
        let history = ask("instructions_history");
        assert_eq!(
            (&history[0]["body"], &history[1]["body"]),
            (&json!("two"), &json!("one"))
        );
        for command in ["instructions_get", "instructions_save"] {
            let body = json!({ "projectId": id(), "version": 0, "body": "x" });
            assert_eq!(code(call(&window, command, body)), "not_found");
        }
    }

    #[test]
    fn conversations_are_renamed_found_and_deleted() {
        let (app, _dir) = app();
        let window = main(&app);
        let (project, other) = (new_project(&window, "A"), new_project(&window, "B"));
        let chat = new_chat(&window, &project);
        let body = json!({ "id": id(), "instanceId": chat, "text": "Una canción" });
        call(&window, "messages_send", body).unwrap();
        let body = |version, title| json!({ "id": chat, "version": version, "title": title });
        let renamed = call(&window, "instances_update", body(1, "Verano")).unwrap();
        assert_eq!(
            (&renamed["title"], &renamed["version"]),
            (&json!("Verano"), &json!(2))
        );
        assert_eq!(
            code(call(&window, "instances_update", body(1, "x"))),
            "version_conflict"
        );
        assert_eq!(
            code(call(&window, "instances_update", body(2, ""))),
            "validation_failed"
        );

        let search = |project: &str, words: &str| {
            let body = json!({ "projectId": project, "words": words });
            call(&window, "instances_search", body).unwrap()
        };
        let found = search(&project, "cancion");
        assert_eq!(found[0]["conversation"]["id"], chat);
        let excerpt = json!([
            { "text": "Una ", "marked": false },
            { "text": "canción", "marked": true },
        ]);
        assert_eq!(found[0]["excerpt"], excerpt);
        assert_eq!(search(&project, "verano")[0]["excerpt"], Value::Null);
        assert_eq!(search(&other, "cancion"), json!([]));

        let delete = |id: &str| call(&window, "instances_delete", json!({ "id": id }));
        assert_eq!(delete(&chat), Ok(json!(true)));
        assert_eq!(search(&project, "cancion"), json!([]));
        assert_eq!(code(delete(&chat)), "not_found");
        assert_eq!(code(delete("x")), "validation_failed");
    }

    #[test]
    fn a_no_deletes_nothing() {
        let (app, _dir) = app();
        let window = main(&app);
        let project = new_project(&window, "Trabajo");
        let chat = new_chat(&window, &project);
        app.state::<Asking>().says_no.store(true, Ordering::Release);
        let delete = |command, id: &str| call(&window, command, json!({ "id": id }));
        assert_eq!(delete("instances_delete", &chat), Ok(json!(false)));
        // After a "no", a page cannot insist.
        assert_eq!(code(delete("projects_delete", &project)), "question_busy");
        assert_eq!(names(&window), ["Personal", "Trabajo"]);
        let body = json!({ "id": chat, "version": 1, "title": "x" });
        call(&window, "instances_update", body).unwrap();
    }

    #[test]
    fn a_name_cannot_change_the_question() {
        for (name, expected) in [
            ("Casa", "Casa"),
            ("", "sin título"),
            ("a\nb\u{202e}c\u{0}d", "a bcd"),
            (&"x".repeat(80), &format!("{}…", "x".repeat(60))),
        ] {
            assert_eq!(shown(name), expected);
        }
    }
}
