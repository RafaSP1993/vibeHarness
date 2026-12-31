//! Commands of the protected window. They check every argument again.

use std::sync::Arc;

use domain::{Action, Effect, Host, Micros};
use security::{KeyError, KeyStore, Secret};
use serde::{Deserialize, Serialize};
use store::audit::{self, Actor, Entry};
use store::{Approval, ApprovalError, Choice, LOCAL, Limits, Project, Retention};
use tauri::State;
use ts_rs::TS;

use crate::status::{AppError, Database};

/// Providers that can have a key, with their usual host.
const PROVIDERS: &[(&str, &str)] = &[
    ("anthropic", "api.anthropic.com"),
    ("gemini", "generativelanguage.googleapis.com"),
    ("mistral", "api.mistral.ai"),
    ("openai", "api.openai.com"),
];
const MAX_HOSTS: usize = 200;
/// 10,000 US dollars, against typing mistakes.
const MAX_COST: i64 = 10_000_000_000;
const MAX_CALLS: u32 = 10_000;

pub(crate) struct Keys(Arc<dyn KeyStore>);

impl Keys {
    /// The demo has its own keys, apart from the real ones.
    #[cfg(all(windows, not(test)))]
    pub(crate) fn new() -> Self {
        let app = if cfg!(feature = "demo") {
            "vibeHarness-demo"
        } else {
            "vibeHarness"
        };
        Self(Arc::new(security::WindowsKeys::new(app)))
    }

    /// For tests and development outside Windows: the keys last as long as the app.
    #[cfg(any(not(windows), test))]
    pub(crate) fn new() -> Self {
        Self(Arc::new(security::MemoryKeys::default()))
    }
}

impl Keys {
    /// For the only exit to the network, and for the copies.
    pub(crate) fn store(&self) -> Arc<dyn KeyStore> {
        self.0.clone()
    }

    /// If something can be sent to the provider. The demo needs no key.
    pub(crate) fn ready(&self, provider: &str) -> bool {
        cfg!(feature = "demo") || provider == LOCAL || matches!(self.0.host(provider), Ok(Some(_)))
    }
}

/// What the user must see before deciding.
#[derive(Serialize, TS)]
#[ts(export)]
pub(crate) struct PendingApproval {
    id: String,
    action_hash: String,
    /// The name of the project.
    project: String,
    tool: String,
    arguments: String,
    effect: ActionEffect,
    /// In ASCII. Only when the action sends data out.
    host: Option<String>,
    private: bool,
    #[ts(type = "number")]
    expires_at: i64,
}

#[derive(Serialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub(crate) enum ActionEffect {
    Inside,
    SendOut,
    ChangeOutside,
}

impl PendingApproval {
    fn new(approval: Approval, projects: &[Project]) -> Self {
        let Action {
            project_id,
            tool,
            arguments,
            effect,
            ..
        } = approval.action;
        let (effect, host) = match effect {
            Effect::Inside => (ActionEffect::Inside, None),
            Effect::SendOut { host } => (ActionEffect::SendOut, Some(host.as_str().into())),
            Effect::ChangeOutside => (ActionEffect::ChangeOutside, None),
        };
        let project = projects.iter().find(|project| project.id == project_id);
        Self {
            id: approval.id.to_string(),
            action_hash: approval.hash.to_string(),
            project: project.map_or_else(|| project_id.to_string(), |found| found.name.clone()),
            tool,
            arguments,
            effect,
            host,
            private: approval.private,
            expires_at: approval.expires_at,
        }
    }
}

#[derive(Serialize, TS)]
#[ts(export)]
pub(crate) struct ProviderKey {
    provider: &'static str,
    /// The only place where the key can be sent.
    host: String,
    state: KeyState,
}

#[derive(Serialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub(crate) enum KeyState {
    Missing,
    Saved,
    /// Windows does not return it, or another program changed it.
    Unreadable,
}

#[derive(Serialize, TS)]
#[ts(export)]
pub(crate) struct ProjectDomains {
    project_id: String,
    name: String,
    hosts: Vec<String>,
}

/// Costs are millionths of a US dollar. Without a value, there is no limit.
#[derive(Deserialize, Serialize, TS)]
#[ts(export)]
pub(crate) struct SpendingLimits {
    // `null` has to be written: a missing value is an error.
    #[serde(deserialize_with = "Option::deserialize")]
    #[ts(type = "number | null")]
    turn_cost: Option<i64>,
    turn_calls: u32,
    #[serde(deserialize_with = "Option::deserialize")]
    #[ts(type = "number | null")]
    day_cost: Option<i64>,
}

#[tauri::command]
pub(crate) async fn approvals_list(
    database: State<'_, Database>,
) -> Result<Vec<PendingApproval>, AppError> {
    let store = database.store()?;
    let pending = store.pending_approvals(store::now()).await;
    let pending = pending.map_err(|error| database.failed(&error))?;
    let projects = store.projects().await;
    let projects = projects.map_err(|error| database.failed(&error))?;
    let show = |approval| PendingApproval::new(approval, &projects);
    Ok(pending.into_iter().map(show).collect())
}

#[tauri::command]
pub(crate) async fn approvals_decide(
    database: State<'_, Database>,
    id: String,
    action_hash: String,
    choice: String,
) -> Result<(), AppError> {
    let id = id.parse().map_err(|_| AppError::invalid("id"))?;
    let hash = action_hash
        .parse()
        .map_err(|_| AppError::invalid("action_hash"))?;
    let choice = match choice.as_str() {
        "allow_once" => Choice::AllowOnce,
        "allow_domain" => Choice::AllowDomain,
        "deny" => Choice::Deny,
        _ => return Err(AppError::invalid("choice")),
    };
    let store = database.store()?;
    let decided = store.decide_approval(id, hash, choice, store::now()).await;
    decided.map_err(|error| {
        let code = match &error {
            ApprovalError::Expired => "approval_expired",
            ApprovalError::NotFound => "approval_not_found",
            ApprovalError::NotPending => "approval_not_pending",
            ApprovalError::ActionChanged => "approval_changed",
            ApprovalError::DomainNotApplicable => "domain_not_applicable",
            ApprovalError::Store(error) => return database.failed(error),
        };
        AppError::refused(code, &error)
    })
}

#[tauri::command]
pub(crate) async fn provider_keys_list(
    keys: State<'_, Keys>,
) -> Result<Vec<ProviderKey>, AppError> {
    let read = |&(provider, usual): &(&'static str, &str)| {
        // One damaged key must not hide the others.
        let (host, state) = match keys.0.host(provider) {
            Ok(Some(host)) => (host.as_str().into(), KeyState::Saved),
            Ok(None) => (usual.into(), KeyState::Missing),
            Err(_) => (usual.into(), KeyState::Unreadable),
        };
        ProviderKey {
            provider,
            host,
            state,
        }
    };
    Ok(PROVIDERS.iter().map(read).collect())
}

#[tauri::command]
pub(crate) async fn provider_key_set(
    database: State<'_, Database>,
    keys: State<'_, Keys>,
    provider: String,
    host: String,
    key: String,
) -> Result<(), AppError> {
    let key = Secret::parse(key).map_err(|_| AppError::invalid("key"))?;
    let provider = known(&provider)?;
    let host = Host::parse(&host).map_err(|_| AppError::invalid("host"))?;
    // Recorded before and after: without a record, the key does not change.
    record(&database, "key_saving", provider).await?;
    keys.0.set(provider, &host, key).map_err(key_error)?;
    record(&database, "key_saved", provider).await
}

#[tauri::command]
pub(crate) async fn provider_key_delete(
    database: State<'_, Database>,
    keys: State<'_, Keys>,
    provider: String,
) -> Result<(), AppError> {
    let provider = known(&provider)?;
    record(&database, "key_deleting", provider).await?;
    keys.0.delete(provider).map_err(key_error)?;
    record(&database, "key_deleted", provider).await
}

#[tauri::command]
pub(crate) async fn domains_list(
    database: State<'_, Database>,
) -> Result<Vec<ProjectDomains>, AppError> {
    let projects = database.store()?.projects().await;
    let projects = projects.map_err(|error| database.failed(&error))?;
    let show = |project: Project| ProjectDomains {
        project_id: project.id.to_string(),
        name: project.name,
        hosts: (project.allowed_hosts.iter())
            .map(|host| host.as_str().into())
            .collect(),
    };
    Ok(projects.into_iter().map(show).collect())
}

/// Replaces the whole list of the project.
#[tauri::command]
pub(crate) async fn domains_save(
    database: State<'_, Database>,
    project_id: String,
    hosts: Vec<String>,
) -> Result<(), AppError> {
    let project_id = project_id
        .parse()
        .map_err(|_| AppError::invalid("project_id"))?;
    let hosts: Result<Vec<_>, _> = hosts.iter().map(|host| Host::parse(host)).collect();
    let hosts = hosts.map_err(|_| AppError::invalid("hosts"))?;
    let store = database.store()?;
    if hosts.len() > MAX_HOSTS {
        // Approvals add sites without this limit, and it must be possible to remove them.
        let saved = store.allowed_hosts(project_id).await;
        let saved = saved.map_err(|error| database.failed(&error))?;
        if hosts.len() >= saved.len() {
            return Err(AppError::invalid("hosts"));
        }
    }
    let saved = store.save_allowed_hosts(project_id, hosts).await;
    saved.map_err(|error| database.failed(&error))
}

#[tauri::command]
pub(crate) async fn budgets_get(database: State<'_, Database>) -> Result<SpendingLimits, AppError> {
    let limits = database.store()?.limits().await;
    let limits = limits.map_err(|error| database.failed(&error))?;
    Ok(SpendingLimits {
        turn_cost: limits.turn_cost.map(Micros::get),
        turn_calls: limits.turn_calls,
        day_cost: limits.day_cost.map(Micros::get),
    })
}

/// The days that the conversations are kept without use. `None` is for ever.
#[tauri::command]
pub(crate) async fn retention_get(database: State<'_, Database>) -> Result<Option<u16>, AppError> {
    let retention = database.store()?.retention().await;
    match retention.map_err(|error| database.failed(&error))? {
        Retention::Forever => Ok(None),
        Retention::Days(days) => Ok(Some(days)),
    }
}

#[tauri::command]
pub(crate) async fn retention_save(
    database: State<'_, Database>,
    days: Option<u16>,
) -> Result<(), AppError> {
    let retention = match days {
        None => Retention::Forever,
        Some(days) if Retention::DAYS.contains(&days) => Retention::Days(days),
        Some(_) => return Err(AppError::invalid("days")),
    };
    let saved = database.store()?.save_retention(retention).await;
    saved.map_err(|error| database.failed(&error))
}

/// How many conversations would be deleted now with so many days.
#[tauri::command]
pub(crate) async fn retention_preview(
    database: State<'_, Database>,
    days: u16,
) -> Result<u32, AppError> {
    let count = database.store()?.count_expired(days, store::now()).await;
    count.map_err(|error| database.failed(&error))
}

#[tauri::command]
pub(crate) async fn budgets_save(
    database: State<'_, Database>,
    limits: SpendingLimits,
) -> Result<(), AppError> {
    let cost = |value: Option<i64>, field| {
        let check = |value| {
            let cost = Micros::new(value).ok();
            let cost = cost.filter(|cost| cost.get() <= MAX_COST);
            cost.ok_or_else(|| AppError::invalid(field))
        };
        value.map(check).transpose()
    };
    if limits.turn_calls > MAX_CALLS {
        return Err(AppError::invalid("turn_calls"));
    }
    let limits = Limits {
        turn_cost: cost(limits.turn_cost, "turn_cost")?,
        turn_calls: limits.turn_calls,
        day_cost: cost(limits.day_cost, "day_cost")?,
    };
    let saved = database.store()?.save_limits(limits).await;
    saved.map_err(|error| database.failed(&error))
}

pub(crate) fn known(provider: &str) -> Result<&'static str, AppError> {
    let mut names = PROVIDERS.iter().map(|(name, _)| *name);
    names
        .find(|name| *name == provider)
        .ok_or_else(|| AppError::invalid("provider"))
}

fn key_error(error: KeyError) -> AppError {
    AppError::refused("key_store_unavailable", &error)
}

async fn record(
    database: &Database,
    action: &'static str,
    provider: &'static str,
) -> Result<(), AppError> {
    let entry = Entry {
        actor: Actor::User,
        action,
        object_id: Some(provider.into()),
        args_hash: None,
    };
    let saved = database
        .store()?
        .write(move |connection| audit::append(connection, &entry));
    saved.await.map_err(|error| database.failed(&error))
}

#[cfg(test)]
mod tests {
    use std::fs;

    use domain::{Id, Labels};
    use serde_json::{Value, json};
    use tauri::async_runtime::block_on;
    use tauri::test::MockRuntime;
    use tauri::{App, Manager, WebviewWindow};

    use super::*;
    use crate::testing::{app, call};
    use crate::windows::{PROTECTED, Section, open_protected};

    /// The project that every database has.
    const PERSONAL: &str = "01980000-0000-7000-8000-000000000001";

    fn open(app: &App<MockRuntime>) -> WebviewWindow<MockRuntime> {
        open_protected(app.handle(), Section::Approvals).unwrap();
        app.get_webview_window(PROTECTED).unwrap()
    }

    /// Creates a request to send private data to `api.example.com`.
    fn request(app: &App<MockRuntime>) -> Approval {
        let action = Action {
            project_id: PERSONAL.parse().unwrap(),
            instance_id: Id::new(),
            tool: "http_request".into(),
            arguments: r#"{"body":"<b>x</b>"}"#.into(),
            effect: Effect::SendOut {
                host: Host::parse("api.example.com").unwrap(),
            },
        };
        let labels = Labels {
            private: true,
            untrusted: false,
        };
        let database = app.state::<Database>();
        let store = database.store().unwrap();
        block_on(store.request_approval(action, labels, store::now())).unwrap()
    }

    fn code(answer: Result<Value, Value>) -> String {
        answer.unwrap_err()["code"].as_str().unwrap().into()
    }

    #[test]
    fn an_approval_shows_the_exact_action() {
        let (app, _dir) = app();
        let window = open(&app);
        assert_eq!(call(&window, "approvals_list", json!({})), Ok(json!([])));
        let approval = request(&app);
        let expected = json!([{
            "id": approval.id.to_string(),
            "action_hash": approval.hash.to_string(),
            "project": "Personal",
            "tool": "http_request",
            "arguments": r#"{"body":"<b>x</b>"}"#,
            "effect": "send_out",
            "host": "api.example.com",
            "private": true,
            "expires_at": approval.expires_at,
        }]);
        assert_eq!(call(&window, "approvals_list", json!({})), Ok(expected));
    }

    #[test]
    fn the_retention_is_one_of_the_offered() {
        let (app, _dir) = app();
        let window = open(&app);
        let get = || call(&window, "retention_get", json!({})).unwrap();
        assert_eq!(get(), Value::Null);
        for days in [json!(30), json!(365), Value::Null] {
            call(&window, "retention_save", json!({ "days": days })).unwrap();
            assert_eq!(get(), days);
        }
        let preview = call(&window, "retention_preview", json!({ "days": 30 }));
        assert_eq!(preview, Ok(json!(0)));
        for days in [0, 1, 366] {
            let answer = call(&window, "retention_save", json!({ "days": days }));
            assert_eq!(code(answer), "validation_failed");
        }
        assert_eq!(get(), Value::Null);
    }

    #[test]
    fn deciding_works_once() {
        for choice in ["allow_once", "allow_domain", "deny"] {
            let (app, _dir) = app();
            let window = open(&app);
            let approval = request(&app);
            let body = json!({
                "id": approval.id.to_string(),
                "actionHash": approval.hash.to_string(),
                "choice": choice,
            });
            call(&window, "approvals_decide", body.clone()).unwrap();
            assert_eq!(call(&window, "approvals_list", json!({})), Ok(json!([])));
            let again = call(&window, "approvals_decide", body);
            assert_eq!(code(again), "approval_not_pending");

            let used = {
                let database = app.state::<Database>();
                let store = database.store().unwrap();
                block_on(store.consume_approval(approval.id, &approval.action, store::now()))
            };
            assert_eq!(used.is_ok(), choice != "deny", "{choice}");
            let domains = call(&window, "domains_list", json!({})).unwrap();
            let hosts = match choice {
                "allow_domain" => json!(["api.example.com"]),
                _ => json!([]),
            };
            let expected = json!([{ "project_id": PERSONAL, "name": "Personal", "hosts": hosts }]);
            assert_eq!(domains, expected);
        }
    }

    #[test]
    fn deciding_with_another_hash_fails() {
        let (app, _dir) = app();
        let window = open(&app);
        let approval = request(&app);
        let body = json!({
            "id": approval.id.to_string(),
            "actionHash": request(&app).hash.to_string(),
            "choice": "allow_once",
        });
        let answer = call(&window, "approvals_decide", body);
        assert_eq!(code(answer), "approval_changed");
        let pending = call(&window, "approvals_list", json!({})).unwrap();
        assert_eq!(pending.as_array().unwrap().len(), 2);
    }

    #[test]
    fn arguments_are_checked_again() {
        let (app, _dir) = app();
        let window = open(&app);
        let id = Id::new().to_string();
        let hash = "0".repeat(64);
        let long = "k".repeat(1025);
        let hosts = vec!["example.com"; 201];
        let key = |provider: &str, host: &str, key: &str| json!({ "provider": provider, "host": host, "key": key });
        let budget = |turn: i64, calls: i64, day: i64| json!({ "limits": { "turn_cost": turn, "turn_calls": calls, "day_cost": day } });
        for (command, body) in [
            (
                "approvals_decide",
                json!({ "id": "", "actionHash": hash, "choice": "deny" }),
            ),
            (
                "approvals_decide",
                json!({ "id": id, "actionHash": "0", "choice": "deny" }),
            ),
            (
                "approvals_decide",
                json!({ "id": id, "actionHash": hash, "choice": "Allow" }),
            ),
            (
                "provider_key_set",
                key("unknown", "example.com", "INVENTED-KEY"),
            ),
            ("provider_key_set", key("mistral", "", "INVENTED-KEY")),
            (
                "provider_key_set",
                key("mistral", "https://example.com", "INVENTED-KEY"),
            ),
            ("provider_key_set", key("mistral", "example.com", "")),
            (
                "provider_key_set",
                key("mistral", "example.com", "INVENTED KEY"),
            ),
            ("provider_key_set", key("mistral", "example.com", &long)),
            ("provider_key_delete", json!({ "provider": "../mistral" })),
            ("domains_save", json!({ "projectId": "x", "hosts": [] })),
            (
                "domains_save",
                json!({ "projectId": id, "hosts": ["*.example.com"] }),
            ),
            ("domains_save", json!({ "projectId": id, "hosts": hosts })),
            ("budgets_save", budget(-1, 1, 1)),
            ("budgets_save", budget(1, 1, MAX_COST + 1)),
            ("budgets_save", budget(1, i64::from(MAX_CALLS) + 1, 1)),
        ] {
            let answer = call(&window, command, body.clone());
            assert_eq!(code(answer), "validation_failed", "{command} {body}");
        }
    }

    #[test]
    fn domains_are_saved_for_each_project() {
        let (app, dir) = app();
        let window = open(&app);
        let other = "01980000-0000-7000-8000-000000000002";
        let database = rusqlite::Connection::open(dir.path().join("vibeharness.db")).unwrap();
        database
            .execute(
                "INSERT INTO projects (id, name, created_at) VALUES (?1, 'Other', 0)",
                [other],
            )
            .unwrap();
        let body = json!({ "projectId": other, "hosts": ["other.example.com"] });
        call(&window, "domains_save", body).unwrap();
        let save = |hosts: Value| {
            let body = json!({ "projectId": PERSONAL, "hosts": hosts });
            call(&window, "domains_save", body).unwrap();
            let list = call(&window, "domains_list", json!({})).unwrap();
            let of = |id| {
                let mut projects = list.as_array().unwrap().iter();
                projects
                    .find(|project| project["project_id"] == id)
                    .unwrap()["hosts"]
                    .clone()
            };
            assert_eq!(of(other), json!(["other.example.com"]));
            of(PERSONAL)
        };
        assert_eq!(
            save(json!(["b.example.com", "A.example.com"])),
            json!(["a.example.com", "b.example.com"])
        );
        assert_eq!(save(json!([])), json!([]));
    }

    #[test]
    fn limits_are_saved() {
        let (app, _dir) = app();
        let window = open(&app);
        let first = json!({ "turn_cost": null, "turn_calls": 25, "day_cost": null });
        assert_eq!(call(&window, "budgets_get", json!({})), Ok(first.clone()));
        let new = json!({ "turn_cost": 0, "turn_calls": 3, "day_cost": 250_000 });
        for limits in [new, first] {
            call(&window, "budgets_save", json!({ "limits": limits })).unwrap();
            assert_eq!(call(&window, "budgets_get", json!({})), Ok(limits));
        }
    }

    #[test]
    fn a_limit_without_a_value_does_not_disappear() {
        let (app, _dir) = app();
        let window = open(&app);
        let saved = json!({ "turn_cost": 1, "turn_calls": 2, "day_cost": 3 });
        call(&window, "budgets_save", json!({ "limits": saved })).unwrap();
        for missing in ["turn_cost", "turn_calls", "day_cost"] {
            let mut limits = saved.clone();
            limits.as_object_mut().unwrap().remove(missing);
            call(&window, "budgets_save", json!({ "limits": limits })).unwrap_err();
        }
        assert_eq!(call(&window, "budgets_get", json!({})), Ok(saved));
    }

    #[test]
    fn no_answer_contains_a_key() {
        let (app, dir) = app();
        let window = open(&app);
        let mistral = |window| {
            let list = call(window, "provider_keys_list", json!({})).unwrap();
            let list = list.as_array().unwrap().clone();
            list.into_iter().find(|key| key["provider"] == "mistral")
        };
        let state = |host: &str, state: &str| {
            Some(json!({ "provider": "mistral", "host": host, "state": state }))
        };
        assert_eq!(mistral(&window), state("api.mistral.ai", "missing"));

        let key = "INVENTED-KEY";
        let body = json!({ "provider": "mistral", "host": "proxy.example.com", "key": key });
        call(&window, "provider_key_set", body).unwrap();
        assert_eq!(mistral(&window), state("proxy.example.com", "saved"));
        // With wrong arguments too, because an error could repeat them.
        for wrong in [
            json!({}),
            json!({ "provider": "other", "host": "a b", "key": key }),
        ] {
            for command in crate::commands::COMMANDS {
                let answer = match call(&window, command, wrong.clone()) {
                    Ok(answer) | Err(answer) => answer.to_string(),
                };
                assert!(!answer.contains(key), "{command}: {answer}");
            }
        }
        call(
            &window,
            "provider_key_delete",
            json!({ "provider": "mistral" }),
        )
        .unwrap();
        let recorded = block_on(app.state::<Database>().store().unwrap().read(|connection| {
            let sql = "SELECT count(*) FROM audit_log
                       WHERE action LIKE 'key_%' AND object_id = 'mistral'";
            Ok(connection.query_row(sql, [], |row| row.get::<_, u32>(0))?)
        }));
        assert_eq!(recorded.unwrap(), 4);
        assert_eq!(mistral(&window), state("api.mistral.ai", "missing"));

        let contains = |bytes: &[u8]| bytes.windows(key.len()).any(|part| part == key.as_bytes());
        for file in fs::read_dir(dir.path()).unwrap() {
            let path = file.unwrap().path();
            assert!(
                !path.is_file() || !contains(&fs::read(&path).unwrap()),
                "{path:?}"
            );
        }
    }

    #[test]
    fn a_key_does_not_change_without_a_record() {
        let (app, _dir) = app();
        let window = open(&app);
        block_on(app.state::<Database>().close());
        let body = json!({ "provider": "mistral", "host": "example.com", "key": "INVENTED-KEY" });
        let answer = call(&window, "provider_key_set", body);
        assert_eq!(code(answer), "database_unavailable");
        assert_eq!(app.state::<Keys>().0.host("mistral"), Ok(None));
    }

    #[test]
    fn a_list_that_is_too_long_can_be_shortened() {
        let (app, _dir) = app();
        let window = open(&app);
        let hosts: Vec<_> = (0..=MAX_HOSTS + 1)
            .map(|number| format!("h{number}.example.com"))
            .collect();
        {
            let database = app.state::<Database>();
            let parsed = hosts
                .iter()
                .map(|host| Host::parse(host).unwrap())
                .collect();
            let store = database.store().unwrap();
            block_on(store.save_allowed_hosts(PERSONAL.parse().unwrap(), parsed)).unwrap();
        }
        let save = |hosts: &[String]| {
            let body = json!({ "projectId": PERSONAL, "hosts": hosts });
            call(&window, "domains_save", body)
        };
        assert_eq!(code(save(&hosts)), "validation_failed");
        save(&hosts[1..]).unwrap();
    }
}
