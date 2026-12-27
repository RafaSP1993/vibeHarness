/// What a conversation has seen. A label is never removed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Labels {
    /// Holds data of the user: files, memory or knowledge.
    pub private: bool,
    /// Holds content that others wrote: web pages, documents or tool results.
    pub untrusted: bool,
}

impl Labels {
    #[must_use]
    pub fn join(self, other: Labels) -> Labels {
        Labels {
            private: self.private || other.private,
            untrusted: self.untrusted || other.untrusted,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn labels_never_clear() {
        let all = [(false, false), (false, true), (true, false), (true, true)]
            .map(|(private, untrusted)| Labels { private, untrusted });
        for a in all {
            for b in all {
                let joined = a.join(b);
                assert_eq!(joined.private, a.private || b.private);
                assert_eq!(joined.untrusted, a.untrusted || b.untrusted);
            }
        }
    }
}
