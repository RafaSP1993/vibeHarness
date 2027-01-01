use domain::{Event, PartKind};

/// Writes the parts of a reply, one after the other.
#[derive(Default)]
pub struct Writer {
    open: Option<PartKind>,
    position: u32,
}

impl Writer {
    /// Continues the open part, or starts another one. Only an unknown part can be empty.
    pub fn write(&mut self, kind: PartKind, text: &str, events: &mut Vec<Event>) {
        let is_unknown = matches!(kind, PartKind::Unknown { .. });
        if text.is_empty() && !is_unknown {
            return;
        }
        if self.open.as_ref() != Some(&kind) {
            self.close(events);
            events.push(Event::PartStarted {
                position: self.position,
                kind: kind.clone(),
            });
            self.open = Some(kind);
        }
        if !text.is_empty() {
            events.push(Event::PartDelta {
                position: self.position,
                text: text.into(),
            });
        }
    }

    pub fn close(&mut self, events: &mut Vec<Event>) {
        if self.open.take().is_some() {
            events.push(Event::PartFinished {
                position: self.position,
            });
            self.position += 1;
        }
    }
}
