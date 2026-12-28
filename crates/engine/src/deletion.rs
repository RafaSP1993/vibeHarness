//! Deletes conversations and projects, also the ones that the user no longer uses.

use std::time::Duration;

use domain::Id;
use store::{Millis, ProjectError, Status, StoreError};

use crate::updates::Update;
use crate::{Engine, SLOW_RETRY, SendError};

const LOG_RETRY: Duration = Duration::from_secs(1);

impl Engine {
    /// Stops its reply too. The rows are deleted later.
    pub async fn delete_instance(&self, id: Id) -> Result<(), SendError> {
        self.store.mark_instance(id).await?;
        self.forget([id]);
        Ok(())
    }

    /// With all its conversations.
    pub async fn delete_project(&self, id: Id) -> Result<(), ProjectError> {
        let running = self.store.mark_project(id).await?;
        self.forget(running);
        Ok(())
    }

    /// Deletes what the user has not used for as long as they chose. It returns how many.
    pub async fn delete_expired(&self, now: Millis) -> Result<usize, StoreError> {
        let marked = self.store.mark_expired(now).await?;
        if marked > 0 {
            self.forget([]);
        }
        Ok(marked)
    }

    fn forget(&self, instances: impl IntoIterator<Item = Id>) {
        let mut state = self.state();
        for id in instances {
            state.refusals.remove(&id);
            if let Some(turn) = state.running.get(&id) {
                turn.end.send_replace(Some(Status::Stopped));
            }
        }
        drop(state);
        self.updates.publish(Update::Reset);
        self.marked.notify_one();
    }

    /// Deletes for ever what is marked, also what an earlier run left. Call it once.
    pub fn start_deleting(&self) {
        let engine = self.clone();
        tokio::spawn(async move {
            // If the app was killed, its log can still have something.
            let mut empty = false;
            loop {
                match engine.store.delete_next_marked().await {
                    Ok(true) => empty = false,
                    Ok(false) if !empty => match engine.store.empty_log().await {
                        Ok(true) => empty = true,
                        Ok(false) => tokio::time::sleep(LOG_RETRY).await,
                        Err(StoreError::Closed) => return,
                        Err(_) => tokio::time::sleep(SLOW_RETRY).await,
                    },
                    Ok(false) => engine.marked.notified().await,
                    Err(StoreError::Closed) => return,
                    Err(_) => tokio::time::sleep(SLOW_RETRY).await,
                }
            }
        });
    }
}
