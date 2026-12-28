mod common;

use std::time::Duration;

use domain::Id;
use engine::Update;
use store::Retention;
use tokio::time::timeout;

use common::*;

async fn until_empty(app: &App) {
    let wait = async {
        loop {
            let left = app.store.read(|connection| {
                let sql = "SELECT count(*) FROM instances";
                Ok(connection.query_row(sql, [], |row| row.get::<_, i64>(0))?)
            });
            if left.await.unwrap() == 0 {
                return;
            }
            pause().await;
        }
    };
    timeout(Duration::from_secs(5), wait)
        .await
        .expect("not deleted");
}

#[tokio::test]
async fn deleting_a_conversation_stops_its_reply() {
    let app = App::new([stuck("One")]).await;
    app.engine.start_deleting();
    app.send("Hola").await;
    app.wait_for_text("One").await;
    let mut window = app.engine.updates().subscribe();
    app.engine.delete_instance(app.chat.id).await.unwrap();
    assert_eq!(window.next().await, Update::Reset);
    assert!(app.engine.delete_instance(app.chat.id).await.is_err());
    until_empty(&app).await;
    assert!(app.try_send("Hola").await.is_err());
    assert!(!app.engine.is_running(app.chat.id));
}

#[tokio::test]
async fn deleting_a_project_stops_its_replies() {
    let app = App::new([stuck("One")]).await;
    app.store.create_project(Id::new(), "Otro").await.unwrap();
    app.engine.start_deleting();
    app.send("Hola").await;
    app.engine
        .delete_project(app.chat.project_id)
        .await
        .unwrap();
    until_empty(&app).await;
}

#[tokio::test]
async fn what_expires_is_deleted() {
    let app = App::new([]).await;
    app.engine.start_deleting();
    let later = store::now() + 31 * 24 * 60 * 60 * 1000;
    assert_eq!(app.engine.delete_expired(later).await.unwrap(), 0);
    let retention = Retention::Days(30);
    app.store.save_retention(retention).await.unwrap();
    assert_eq!(app.engine.delete_expired(later).await.unwrap(), 1);
    until_empty(&app).await;
}
