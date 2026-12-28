//! The messages that wait until the reply before them ends.

use domain::Id;
use store::{Hurried, NewMessage, Waiting};

use crate::updates::Update;
use crate::{Engine, MAX_MESSAGE, SendError, whole};

impl Engine {
    /// In the order in which they will be sent.
    pub async fn waiting(&self, instance_id: Id) -> Result<Vec<Waiting>, SendError> {
        Ok(self.store.waiting(instance_id).await?)
    }

    /// `version` is the one that the user was seeing.
    pub async fn edit_waiting(&self, id: Id, version: u32, text: &str) -> Result<(), SendError> {
        if text.trim().is_empty() || text.len() > MAX_MESSAGE {
            return Err(SendError::Invalid);
        }
        if let Some(message) = self.store.waiting_message(id).await? {
            let text = text.into();
            self.check_fits(&NewMessage { text, ..message }).await?;
        }
        let edited = self.store.edit_waiting(id, version, text.into()).await?;
        self.queue_changed(edited);
        Ok(())
    }

    /// It can already have been removed.
    pub async fn remove_waiting(&self, id: Id) -> Result<(), SendError> {
        if let Some(instance_id) = self.store.remove_waiting(id).await? {
            self.queue_changed(instance_id);
        }
        Ok(())
    }

    /// Stops the reply, keeping its text, and sends this message. The others follow it.
    pub async fn send_now(&self, id: Id) -> Result<(), SendError> {
        let engine = self.clone();
        whole(async move {
            engine.check_open()?;
            if let Some(message) = engine.store.waiting_message(id).await? {
                // With a reply in the middle, its end checks it.
                if !engine.is_running(message.instance_id) {
                    engine.check_fits(&message).await?;
                }
            }
            match engine.store.hurry(id).await? {
                Hurried::Started {
                    turn_id,
                    instance_id,
                } => {
                    engine.queue_changed(instance_id);
                    engine.start(turn_id, instance_id).await;
                }
                Hurried::Next {
                    running,
                    instance_id,
                } => {
                    engine.queue_changed(instance_id);
                    engine.stop(running);
                }
            }
            Ok(())
        })
        .await
    }

    pub(crate) fn queue_changed(&self, instance_id: Id) {
        self.updates.publish(Update::QueueChanged { instance_id });
    }
}
