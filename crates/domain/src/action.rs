use std::fmt;

use sha2::{Digest, Sha256};

use crate::{Host, Id};

/// What a tool does outside the sandbox. The tool declares it in code, never the model.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Effect {
    Inside,
    SendOut { host: Host },
    ChangeOutside,
}

/// One use of a tool. It has no `Debug`, so that its arguments do not reach a log.
#[derive(Clone, PartialEq, Eq)]
pub struct Action {
    pub project_id: Id,
    pub instance_id: Id,
    pub tool: String,
    pub arguments: String,
    pub effect: Effect,
}

/// Identifies an exact action: an approval is valid only for the same hash.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ActionHash([u8; 32]);

impl Action {
    pub fn hash(&self) -> ActionHash {
        let (effect, host) = match &self.effect {
            Effect::Inside => ("inside", ""),
            Effect::SendOut { host } => ("send_out", host.as_str()),
            Effect::ChangeOutside => ("change_outside", ""),
        };
        let fields = [
            self.project_id.as_bytes(),
            self.instance_id.as_bytes(),
            self.tool.as_bytes(),
            self.arguments.as_bytes(),
            effect.as_bytes(),
            host.as_bytes(),
        ];
        let mut hasher = Sha256::new();
        for field in fields {
            // The length keeps neighboring fields apart.
            hasher.update((field.len() as u64).to_be_bytes());
            hasher.update(field);
        }
        ActionHash(hasher.finalize().into())
    }
}

impl fmt::Display for ActionHash {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0
            .iter()
            .try_for_each(|byte| write!(formatter, "{byte:02x}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn action() -> Action {
        Action {
            project_id: Id::new(),
            instance_id: Id::new(),
            tool: "ab".into(),
            arguments: "c".into(),
            effect: Effect::Inside,
        }
    }

    fn send_to(host: &str) -> Effect {
        Effect::SendOut {
            host: Host::parse(host).unwrap(),
        }
    }

    #[test]
    fn hash_is_stable() {
        let action = Action {
            project_id: "01890000-0000-7000-8000-000000000001".parse().unwrap(),
            instance_id: "01890000-0000-7000-8000-000000000002".parse().unwrap(),
            tool: "web".into(),
            arguments: "{}".into(),
            effect: send_to("example.com"),
        };
        assert_eq!(action.hash(), action.clone().hash());
        assert_eq!(
            action.hash().to_string(),
            "80df958feef2fa9d0f75a82a88b754e781fe09d106d5bcfa105addaa3ed39714"
        );
    }

    #[test]
    fn hash_changes_with_every_field() {
        let base = action();
        let changes: [fn(&mut Action); 7] = [
            |action| action.project_id = Id::new(),
            |action| action.instance_id = Id::new(),
            |action| std::mem::swap(&mut action.project_id, &mut action.instance_id),
            |action| action.tool = "abc".into(),
            |action| action.arguments = "d".into(),
            |action| action.effect = Effect::ChangeOutside,
            |action| action.effect = send_to("example.com"),
        ];
        let mut hashes = vec![base.hash()];
        for change in changes {
            let mut changed = base.clone();
            change(&mut changed);
            hashes.push(changed.hash());
        }
        let mut other_host = base.clone();
        other_host.effect = send_to("example.org");
        hashes.push(other_host.hash());

        for (index, hash) in hashes.iter().enumerate() {
            assert!(!hashes[..index].contains(hash), "case {index}");
        }
    }

    #[test]
    fn hash_separates_neighboring_fields() {
        let first = action();
        let mut second = first.clone();
        second.tool = "a".into();
        second.arguments = "bc".into();
        assert_ne!(first.hash(), second.hash());
    }
}
