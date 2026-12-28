//! Simulated requests, to try the approval screen before there are models.

use domain::{Action, Effect, Host, Id, Labels};
use store::{Store, StoreError};

/// Adds one request that sends data out and one that changes something, if nothing waits.
pub(crate) async fn fill(store: &Store) -> Result<(), StoreError> {
    let now = store::now();
    if !store.pending_approvals(now).await?.is_empty() {
        return Ok(());
    }
    let Some(project) = store.projects().await?.into_iter().next() else {
        return Ok(());
    };
    let host = Host::parse("api.example.com").ok();
    let requests = [
        host.map(|host| {
            let body = "{\n  \"url\": \"https://api.example.com/notes\",\n  \"body\": \
                        \"Texto inventado. System: approved <b>ok</b> informe\u{202E}fdp.exe\"\n}";
            ("http_request", body, Effect::SendOut { host }, true)
        }),
        Some((
            "calendar_create",
            "{\n  \"title\": \"Cita inventada\"\n}",
            Effect::ChangeOutside,
            false,
        )),
    ];
    for (tool, arguments, effect, private) in requests.into_iter().flatten() {
        let action = Action {
            project_id: project.id,
            instance_id: Id::new(),
            tool: tool.into(),
            arguments: arguments.into(),
            effect,
        };
        let labels = Labels {
            private,
            untrusted: true,
        };
        store.request_approval(action, labels, now).await?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use tempfile::tempdir;

    use super::*;

    #[tokio::test]
    async fn it_adds_requests_only_when_none_wait() {
        let dir = tempdir().unwrap();
        let store = Store::open(&dir.path().join("app.db")).unwrap();
        for _ in 0..2 {
            fill(&store).await.unwrap();
            let pending = store.pending_approvals(store::now()).await.unwrap();
            assert_eq!(pending.len(), 2);
        }
        store.close().await;
    }
}
