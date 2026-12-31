//! The real configuration and commands, without real windows.

use std::path::Path;

use domain::Id;
use serde_json::{Value, json};
use tauri::ipc::{CallbackFn, InvokeBody, InvokeResponseBody};
use tauri::test::{INVOKE_KEY, MockRuntime, get_ipc_response, mock_builder};
use tauri::webview::InvokeRequest;
use tauri::{App, Manager, WebviewWindow};
use tempfile::{TempDir, tempdir};

use crate::windows::MAIN;
use crate::{commands_of, context, prepare};

pub(crate) fn app() -> (App<MockRuntime>, TempDir) {
    let dir = tempdir().unwrap();
    (app_in(dir.path()), dir)
}

pub(crate) fn app_in(folder: &Path) -> App<MockRuntime> {
    let app = commands_of(mock_builder()).build(context()).unwrap();
    prepare(app.handle(), folder).unwrap();
    app
}

pub(crate) fn call(
    window: &WebviewWindow<MockRuntime>,
    command: &str,
    body: Value,
) -> Result<Value, Value> {
    let request = InvokeRequest {
        cmd: command.into(),
        callback: CallbackFn(0),
        error: CallbackFn(1),
        url: window.url().unwrap(),
        body: InvokeBody::Json(body),
        headers: Default::default(),
        invoke_key: INVOKE_KEY.into(),
    };
    get_ipc_response(window, request).map(|body| match body {
        InvokeResponseBody::Json(text) => serde_json::from_str(&text).unwrap(),
        InvokeResponseBody::Raw(_) => panic!("no command answers with bytes"),
    })
}

pub(crate) fn main(app: &App<MockRuntime>) -> WebviewWindow<MockRuntime> {
    app.get_webview_window(MAIN).unwrap()
}

pub(crate) const PERSONAL: &str = "01980000-0000-7000-8000-000000000001";

pub(crate) fn new_chat(window: &WebviewWindow<MockRuntime>) -> String {
    let models = call(window, "models_list", json!({ "projectId": PERSONAL })).unwrap();
    let id = Id::new().to_string();
    let body = json!({ "id": id, "projectId": PERSONAL, "modelId": models[0]["id"] });
    let made = call(window, "instances_create", body).unwrap();
    made["id"].as_str().unwrap().into()
}

pub(crate) fn send(
    window: &WebviewWindow<MockRuntime>,
    chat: &str,
    text: &str,
) -> Result<Value, Value> {
    let id = Id::new().to_string();
    let body = json!({ "id": id, "instanceId": chat, "text": text });
    call(window, "messages_send", body)
}
