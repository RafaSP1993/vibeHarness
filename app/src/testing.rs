//! The real configuration and commands, without real windows.

use std::path::Path;

use serde_json::Value;
use tauri::ipc::{CallbackFn, InvokeBody, InvokeResponseBody};
use tauri::test::{INVOKE_KEY, MockRuntime, get_ipc_response, mock_builder};
use tauri::webview::InvokeRequest;
use tauri::{App, WebviewWindow};
use tempfile::{TempDir, tempdir};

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
