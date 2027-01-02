use domain::{Id, Micros, Rates};
use rusqlite::Connection;
use store::{LOCAL, Model, Store};
use tempfile::{TempDir, tempdir};

fn new_store() -> (TempDir, Store) {
    let dir = tempdir().unwrap();
    let store = Store::open(&dir.path().join("app.db")).unwrap();
    (dir, store)
}

fn millionths(rates: Rates) -> [i64; 4] {
    [rates.input, rates.cached, rates.cache_write, rates.output].map(Micros::get)
}

/// All of them, also the ones that cannot be chosen, with the price of a moment.
async fn catalog(store: &Store, at: i64) -> Vec<Model> {
    let read = store.read(|connection| {
        let mut statement = connection.prepare("SELECT id FROM models ORDER BY id")?;
        let ids = statement.query_map([], |row| row.get::<_, String>(0))?;
        Ok(ids.collect::<Result<Vec<_>, _>>()?)
    });
    let mut models = Vec::new();
    for id in read.await.unwrap() {
        let id: Id = id.parse().unwrap();
        let model = store.model_at(id, at).await.unwrap();
        models.push(model.unwrap_or_else(|| panic!("{id} has no price")));
    }
    models
}

async fn price(store: &Store, name: &str, at: i64) -> [i64; 4] {
    let models = catalog(store, at).await;
    let model = models.iter().find(|model| model.name == name).unwrap();
    millionths(model.prices.normal)
}

/// 2026-12-31T00:00Z.
const TODAY: i64 = 1_798_675_200_000;
const DAY: i64 = 24 * 60 * 60 * 1000;

#[tokio::test]
async fn every_model_has_a_price_today() {
    let (_dir, store) = new_store();
    let models = catalog(&store, TODAY).await;
    let names: Vec<_> = models
        .iter()
        .map(|model| format!("{} {}", model.provider, model.name))
        .collect();
    let expected = [
        "mistral mistral-large-4-0",
        "mistral mistral-medium-3-5",
        "mistral mistral-small-2603",
        "anthropic claude-opus-5-6",
        "anthropic claude-sonnet-5-6",
        "anthropic claude-haiku-5-5",
        "openai gpt-6.3-astra",
        "openai gpt-6.2-sol",
        "openai gpt-6-luna",
        "gemini gemini-4-carbon",
        "gemini gemini-4-hydrogen",
        "gemini gemini-3.8-flash",
    ];
    assert_eq!(names, expected);
    for model in models {
        let mistral = model.provider == "mistral";
        assert_eq!(model.max_output, if mistral { 16_384 } else { 32_768 });
        assert_eq!(model.effort.as_deref(), (!mistral).then_some("medium"));
        let all = [
            Some(model.prices.normal),
            model.prices.long.map(|long| long.rates),
        ];
        for [input, cached, cache_write, output] in all.into_iter().flatten().map(millionths) {
            assert!(cached > 0 && cached < input, "{}", model.name);
            assert!(cache_write >= input && output > input, "{}", model.name);
        }
    }
}

#[tokio::test]
async fn long_requests_have_their_price() {
    let (_dir, store) = new_store();
    let mut long = Vec::new();
    for model in catalog(&store, TODAY).await {
        if let Some(found) = model.prices.long {
            long.push((model.name, found.over, millionths(found.rates)));
        }
    }
    let expected = [
        (
            "claude-haiku-5-5",
            100_000,
            [500_000, 50_000, 625_000, 2_500_000],
        ),
        (
            "gpt-6.3-astra",
            272_000,
            [16_000_000, 800_000, 20_000_000, 60_000_000],
        ),
        (
            "gpt-6.2-sol",
            272_000,
            [4_000_000, 200_000, 5_000_000, 15_000_000],
        ),
        ("gpt-6-luna", 272_000, [200_000, 20_000, 250_000, 750_000]),
    ];
    assert_eq!(
        long,
        expected.map(|(name, over, rates)| (name.into(), over, rates))
    );
}

#[tokio::test]
async fn a_price_starts_on_its_day() {
    let (_dir, store) = new_store();
    let year = TODAY + DAY;
    let flash = "gemini-3.8-flash";
    let old = [750_000, 75_000, 750_000, 3_750_000];
    let new = [1_500_000, 150_000, 1_500_000, 7_500_000];
    assert_eq!(price(&store, flash, year - 1).await, old);
    assert_eq!(price(&store, flash, year).await, new);
    let writes = year + 11 * DAY;
    for (name, before, after) in [
        ("gemini-4-carbon", 4_000_000, 5_000_000),
        ("gemini-4-hydrogen", 1_500_000, 1_875_000),
    ] {
        assert_eq!(price(&store, name, writes - 1).await[2], before);
        assert_eq!(price(&store, name, writes).await[2], after);
    }
}

#[tokio::test]
async fn only_what_can_be_called_can_be_chosen() {
    let (_dir, store) = new_store();
    let models = store.models().await.unwrap();
    let providers: Vec<_> = models.iter().map(|model| &*model.provider).collect();
    assert_eq!(providers[..3], ["mistral"; 3]);
    assert_eq!(providers[3..6], ["anthropic"; 3]);
    assert_eq!(providers[6..9], ["openai"; 3]);
    assert_eq!(providers[9..], ["gemini"; 3]);
}

#[test]
fn a_long_price_is_whole_or_not_there() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("app.db");
    drop(Store::open(&path).unwrap());
    let connection = Connection::open(&path).unwrap();
    for column in ["over", "input", "cached", "cache_write", "output"] {
        let sql = format!("UPDATE model_prices SET long_{column} = 1 WHERE long_over IS NULL");
        assert!(connection.execute(&sql, []).is_err(), "{column}");
        let sql = format!("UPDATE model_prices SET long_{column} = NULL WHERE long_over > 0");
        assert!(connection.execute(&sql, []).is_err(), "{column}");
    }
}

#[tokio::test]
async fn migration_007_keeps_every_conversation() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("app.db");
    let old = Connection::open(&path).unwrap();
    for step in [
        include_str!("../src/migrations/001_init.sql"),
        include_str!("../src/migrations/002_security.sql"),
        include_str!("../src/migrations/003_optional_limits.sql"),
        include_str!("../src/migrations/004_conversations.sql"),
        include_str!("files/version-4.sql"),
        include_str!("../src/migrations/005_projects.sql"),
        include_str!("../src/migrations/006_search.sql"),
        "INSERT INTO usage_history VALUES ('2026-12-28', 'p', 'm', 1, 0, 1, 1, 1, 1, 1, 5)",
    ] {
        old.execute_batch(step).unwrap();
    }
    old.pragma_update(None, "user_version", 6).unwrap();
    drop(old);

    let store = Store::open(&path).unwrap();

    let chat: Id = "01990000-0000-7000-8000-000000000001".parse().unwrap();
    let messages = store.messages(chat, None).await.unwrap().items;
    assert_eq!(messages.len(), 2);
    let call = messages[1].call.as_ref().unwrap();
    assert_eq!((call.cost.get(), call.cost_is_maximum), (12, false));
    let read = store.read(|connection| {
        let number = |sql| connection.query_row(sql, [], |row| row.get::<_, i64>(0));
        Ok([
            number("SELECT count(*) FROM pragma_foreign_key_check")?,
            // Nobody saved whether it was exact.
            number("SELECT has_maximum FROM usage_history")?,
            number("SELECT count(*) FROM model_prices WHERE cache_write < input")?,
        ])
    });
    assert_eq!(read.await.unwrap(), [0, 1, 0]);
}

async fn local(store: &Store) -> Vec<Model> {
    let models = store.models().await.unwrap();
    models
        .into_iter()
        .filter(|one| one.provider == LOCAL)
        .collect()
}

#[tokio::test]
async fn a_local_model_is_saved_without_cost() {
    let (_dir, store) = new_store();
    let first = store.save_local_model("qwen3:8b", 16_384).await.unwrap();
    assert_eq!(
        (first.name.as_str(), first.shown_name.as_str()),
        ("qwen3:8b", "qwen3:8b")
    );
    assert_eq!((first.context_window, first.max_output), (16_384, 4_096));
    assert_eq!(
        (first.effort.as_deref(), millionths(first.prices.normal)),
        (None, [0; 4])
    );
    assert_eq!(local(&store).await, std::slice::from_ref(&first));
    // Mistral is still the default one.
    assert_eq!(store.models().await.unwrap()[0].provider, "mistral");

    // Again only changes its context.
    let again = store.save_local_model("qwen3:8b", 32_768).await.unwrap();
    assert_eq!(
        (again.id, again.context_window, again.max_output),
        (first.id, 32_768, 8_192)
    );
    assert_eq!(local(&store).await, [again]);
}

#[tokio::test]
async fn a_local_model_that_is_taken_out_can_come_back() {
    let (_dir, store) = new_store();
    let saved = store.save_local_model("qwen3:8b", 16_384).await.unwrap();
    let project_id = "01980000-0000-7000-8000-000000000001".parse().unwrap();
    let mut project = store.project_providers(project_id).await.unwrap();
    project.allowed.push(LOCAL.into());
    project.fallback = Some(saved.id);
    store.save_project_providers(project).await.unwrap();

    assert!(store.disable_local_model(saved.id).await.unwrap());
    assert_eq!(local(&store).await, []);
    // Nothing answers with it any more.
    let project = store.project_providers(project_id).await.unwrap();
    assert_eq!(project.fallback, None);
    assert!(!store.disable_local_model(saved.id).await.unwrap());

    let back = store.save_local_model("qwen3:8b", 8_192).await.unwrap();
    assert_eq!(back.id, saved.id);
    assert_eq!(local(&store).await.len(), 1);
}

#[tokio::test]
async fn only_a_local_model_can_be_taken_out() {
    let (_dir, store) = new_store();
    let before = store.models().await.unwrap();
    assert!(!store.disable_local_model(before[0].id).await.unwrap());
    assert!(!store.disable_local_model(Id::new()).await.unwrap());
    assert_eq!(store.models().await.unwrap().len(), before.len());
}
