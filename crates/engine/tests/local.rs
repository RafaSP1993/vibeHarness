mod common;

use std::sync::Arc;
use std::time::Duration;

use common::{App, allow, model, shown, try_ask, turn_of};
use engine::simulated::{Simulated, reply};
use engine::{Engine, SendError, Updates};
use providers::Providers;
use store::{LOCAL, Status};

const NAME: &str = "qwen3:0.6b";

/// An app with a model of this computer, with room for 8,192 tokens.
async fn with_local() -> (App, Arc<Simulated>) {
    let mut app = App::new([]).await;
    let local = Arc::new(Simulated::named(LOCAL, "ollama.chat.v1"));
    let list = Providers::new(vec![app.model.clone(), local.clone()]);
    app.engine = Engine::new(app.store.clone(), list, Updates::default());
    app.store.save_local_model(NAME, 8_192).await.unwrap();
    allow(&app, &["mistral", LOCAL]).await;
    (app, local)
}

#[tokio::test]
async fn a_local_call_costs_nothing_and_counts() {
    let (app, local) = with_local().await;
    // Without money, it still works.
    app.limit(Some(0), Some(0)).await;
    local.next(reply("Hi", Duration::ZERO));
    turn_of(try_ask(&app, NAME, "Hola").await);
    let messages = app.ended().await;
    assert_eq!(shown(&messages[1]), "Hi");
    let call = messages[1].call.as_ref().unwrap();
    assert_eq!((call.cost.get(), call.cost_is_maximum), (0, false));
    let input = &local.received()[0];
    assert_eq!((input.context_window, input.max_output), (8_192, 2_048));

    // The calls of a turn have their limit too.
    let limits = store::Limits {
        turn_cost: None,
        turn_calls: 0,
        day_cost: None,
    };
    app.store.save_limits(limits).await.unwrap();
    turn_of(try_ask(&app, NAME, "Hola").await);
    let messages = app.ended().await;
    assert_eq!(messages.last().unwrap().turn_status, Status::Failed);
    assert_eq!(local.received().len(), 1);
}

#[tokio::test]
async fn a_long_conversation_is_refused_before_the_call() {
    let (app, local) = with_local().await;
    let answer = try_ask(&app, NAME, &"a".repeat(6_200)).await;
    assert!(matches!(answer, Err(SendError::ContextTooLarge)));
    assert_eq!(app.messages().await.len(), 0);
    let id = model(&app, NAME).await;
    app.store.save_local_model(NAME, 16_384).await.unwrap();
    assert_eq!(model(&app, NAME).await, id);
    turn_of(try_ask(&app, NAME, &"a".repeat(6_200)).await);
    app.ended().await;
    assert_eq!(local.received().len(), 1);
}
