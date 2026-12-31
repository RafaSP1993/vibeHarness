//! Each file of tests uses only some of these.
#![allow(dead_code)]

use std::sync::Arc;
use std::time::Duration;

use domain::{CallError, Charged, ErrorKind, Id, Micros, Part, PartBody};
use engine::simulated::{Simulated, Step, reply};
use engine::{Engine, NewMessage, SendError, Updates};
use providers::Providers;
use store::{Instance, Limits, Started, Status, Store, StoredMessage};
use tempfile::{TempDir, tempdir};
use tokio::time::timeout;

pub const PERSONAL: &str = "01980000-0000-7000-8000-000000000001";
pub const QUICK: Duration = Duration::from_millis(1);
pub const LONG: Duration = Duration::from_secs(600);
/// Much less than `LONG`, and enough for a slow disk.
pub const SOON: Duration = Duration::from_secs(20);
/// 100 tokens read and 50 written, with the price of the default model.
pub const COST: i64 = 175;

pub struct App {
    pub engine: Engine,
    pub store: Store,
    pub model: Arc<Simulated>,
    pub chat: Instance,
    _dir: TempDir,
}

impl App {
    pub async fn new(scripts: impl IntoIterator<Item = Vec<Step>>) -> Self {
        let dir = tempdir().unwrap();
        let store = Store::open(&dir.path().join("app.db")).unwrap();
        let model = Arc::new(Simulated::new(scripts));
        Self {
            engine: Engine::new(
                store.clone(),
                Providers::new(vec![model.clone()]),
                Updates::default(),
            ),
            chat: new_chat(&store).await,
            store,
            model,
            _dir: dir,
        }
    }

    pub async fn try_send(&self, text: &str) -> Result<Started, SendError> {
        let message = NewMessage::new(Id::new(), self.chat.id, text.into());
        self.engine.send(message).await
    }

    pub async fn send(&self, text: &str) -> Id {
        turn_of(self.try_send(text).await)
    }

    pub async fn messages(&self) -> Vec<StoredMessage> {
        messages(&self.store, &self.chat).await
    }

    /// The messages once nothing runs.
    pub async fn ended(&self) -> Vec<StoredMessage> {
        ended(&self.store, &self.chat).await
    }

    pub async fn limit(&self, turn_cost: Option<i64>, day_cost: Option<i64>) {
        let micros = |value| Micros::new(value).unwrap();
        let limits = Limits {
            turn_cost: turn_cost.map(micros),
            turn_calls: 25,
            day_cost: day_cost.map(micros),
        };
        self.store.save_limits(limits).await.unwrap();
    }

    /// How many tokens fit in every model.
    pub async fn window(&self, tokens: u32) {
        let sql = format!("UPDATE models SET context_window = {tokens}");
        self.store
            .write(move |connection| Ok(connection.execute(&sql, [])?))
            .await
            .unwrap();
    }

    pub fn calls(&self) -> usize {
        self.model.received().len()
    }

    pub async fn wait_for_text(&self, text: &str) {
        self.wait_for(1, text).await;
    }

    /// What the window shows of the reply, that may not be saved yet.
    pub async fn wait_for_live(&self, text: &str) {
        let expected = [PartBody::Text(text.into())];
        let wait = async {
            while self
                .engine
                .updates()
                .running(self.chat.id)
                .is_none_or(|live| live.parts != expected)
            {
                pause().await;
            }
        };
        timeout(SOON, wait).await.expect("no text");
    }

    pub async fn wait_for(&self, position: usize, text: &str) {
        let wait = async {
            while self.messages().await.get(position).map(shown).as_deref() != Some(text) {
                pause().await;
            }
        };
        timeout(SOON, wait).await.expect("no text");
    }
}

pub async fn new_chat(store: &Store) -> Instance {
    let model = store.models().await.unwrap()[0].id;
    let project = PERSONAL.parse().unwrap();
    let made = store.create_instance(Id::new(), project, model).await;
    made.unwrap()
}

pub async fn messages(store: &Store, chat: &Instance) -> Vec<StoredMessage> {
    store.messages(chat.id, None).await.unwrap().items
}

pub async fn ended(store: &Store, chat: &Instance) -> Vec<StoredMessage> {
    loop {
        let messages = messages(store, chat).await;
        if messages.iter().all(|m| m.turn_status != Status::Running) {
            return messages;
        }
        pause().await;
    }
}

/// Also with the clock of the test stopped, it lets the database work.
pub async fn pause() {
    tokio::task::spawn_blocking(|| std::thread::sleep(Duration::from_millis(5)))
        .await
        .unwrap();
}

pub fn turn_of(started: Result<Started, SendError>) -> Id {
    match started {
        Ok(Started::New { turn_id }) => turn_id,
        other => panic!("{other:?}"),
    }
}

pub fn shown(message: &StoredMessage) -> String {
    let text = |part: &Part| match part.body() {
        PartBody::Text(text) => text.clone(),
        other => format!("[{other:?}]"),
    };
    message.parts.iter().map(text).collect()
}

pub fn failure(kind: ErrorKind) -> CallError {
    CallError {
        kind,
        code: None,
        retry_after: None,
        charged: Charged::No,
    }
}

/// Writes one piece and then says nothing else.
pub fn stuck(text: &str) -> Vec<Step> {
    let mut steps = reply(text, Duration::ZERO);
    steps.truncate(3);
    steps.push(Step::Wait(LONG));
    steps
}

pub const CLAUDE: &str = "claude-opus-5-6";
pub const MISTRAL: &str = "mistral-large-4-0";

/// An app that also has Claude.
pub async fn two_providers() -> (App, Arc<Simulated>) {
    let mut app = App::new([]).await;
    let claude = Arc::new(Simulated::named("anthropic", "claude.v1"));
    let list = Providers::new(vec![app.model.clone(), claude.clone()]);
    app.engine = Engine::new(app.store.clone(), list, Updates::default());
    enable(&app).await;
    allow(&app, &["anthropic", "mistral"]).await;
    (app, claude)
}

pub async fn enable(app: &App) {
    let sql = "UPDATE models SET enabled = 1";
    let write = app
        .store
        .write(|connection| Ok(connection.execute(sql, [])?));
    write.await.unwrap();
}

pub async fn allow(app: &App, names: &[&str]) {
    let project = app.chat.project_id;
    let mut list = app.store.project_providers(project).await.unwrap();
    list.allowed = names.iter().map(ToString::to_string).collect();
    app.store.save_project_providers(list).await.unwrap();
}

pub async fn model(app: &App, name: &str) -> Id {
    let models = app.store.models().await.unwrap();
    models.iter().find(|model| model.name == name).unwrap().id
}

pub async fn try_ask(app: &App, name: &str, text: &str) -> Result<Started, SendError> {
    let mut message = NewMessage::new(Id::new(), app.chat.id, text.into());
    message.model_id = Some(model(app, name).await);
    app.engine.send(message).await
}

pub async fn ask(app: &App, name: &str, text: &str) {
    turn_of(try_ask(app, name, text).await);
    app.ended().await;
}
