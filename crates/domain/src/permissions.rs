use crate::{Action, Effect, Host, Labels};

/// What the user set for a tool in a project.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Deny,
    Ask,
    Allow,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Decision {
    Allow,
    Ask(Reason),
    Deny(Reason),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reason {
    ToolNotAllowed,
    ToolAsks,
    PrivateData,
}

/// The rules of the project for one tool.
#[derive(Clone, Copy, Debug)]
pub struct Rules<'a> {
    /// `None` when the project does not have the tool.
    pub mode: Option<Mode>,
    pub allowed_hosts: &'a [Host],
}

/// Decides if an action runs, asks the user or is refused.
pub fn decide(action: &Action, labels: Labels, rules: &Rules) -> Decision {
    match rules.mode {
        None | Some(Mode::Deny) => return Decision::Deny(Reason::ToolNotAllowed),
        Some(Mode::Ask) => return Decision::Ask(Reason::ToolAsks),
        Some(Mode::Allow) => {}
    }
    let may_leave = match &action.effect {
        Effect::Inside => true,
        Effect::SendOut { host } => rules.allowed_hosts.contains(host),
        Effect::ChangeOutside => false,
    };
    if labels.private && !may_leave {
        Decision::Ask(Reason::PrivateData)
    } else {
        Decision::Allow
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Id;

    const PRIVATE: Labels = Labels {
        private: true,
        untrusted: false,
    };
    const UNTRUSTED: Labels = Labels {
        private: false,
        untrusted: true,
    };

    fn host(text: &str) -> Host {
        Host::parse(text).unwrap()
    }

    fn send_to(text: &str) -> Effect {
        Effect::SendOut { host: host(text) }
    }

    fn decide_for(
        effect: Effect,
        labels: Labels,
        mode: Option<Mode>,
        allowed: &[Host],
    ) -> Decision {
        let action = Action {
            project_id: Id::new(),
            instance_id: Id::new(),
            tool: "tool".into(),
            arguments: "{}".into(),
            effect,
        };
        let rules = Rules {
            mode,
            allowed_hosts: allowed,
        };
        decide(&action, labels, &rules)
    }

    #[test]
    fn a_tool_without_permission_is_refused() {
        for mode in [None, Some(Mode::Deny)] {
            for labels in [Labels::default(), PRIVATE] {
                assert_eq!(
                    decide_for(Effect::Inside, labels, mode, &[]),
                    Decision::Deny(Reason::ToolNotAllowed)
                );
            }
        }
    }

    #[test]
    fn a_tool_that_asks_always_asks() {
        let allowed = [host("example.com")];
        for labels in [
            Labels::default(),
            UNTRUSTED,
            PRIVATE,
            PRIVATE.join(UNTRUSTED),
        ] {
            for effect in [
                Effect::Inside,
                send_to("example.com"),
                Effect::ChangeOutside,
            ] {
                assert_eq!(
                    decide_for(effect, labels, Some(Mode::Ask), &allowed),
                    Decision::Ask(Reason::ToolAsks)
                );
            }
        }
    }

    #[test]
    fn private_data_asks_before_leaving() {
        let allowed = [host("example.com")];
        let asks = [
            Effect::ChangeOutside,
            send_to("api.example.com"),
            send_to("example.com.evil.net"),
        ];
        for effect in asks {
            assert_eq!(
                decide_for(effect.clone(), PRIVATE, Some(Mode::Allow), &allowed),
                Decision::Ask(Reason::PrivateData),
                "{effect:?}"
            );
        }
        for effect in [Effect::Inside, send_to("example.com")] {
            assert_eq!(
                decide_for(effect.clone(), PRIVATE, Some(Mode::Allow), &allowed),
                Decision::Allow,
                "{effect:?}"
            );
        }
    }

    #[test]
    fn without_private_data_an_allowed_tool_runs() {
        for labels in [Labels::default(), UNTRUSTED] {
            for effect in [
                Effect::Inside,
                send_to("example.com"),
                Effect::ChangeOutside,
            ] {
                assert_eq!(
                    decide_for(effect, labels, Some(Mode::Allow), &[]),
                    Decision::Allow
                );
            }
        }
    }

    #[test]
    fn private_data_never_leaves_without_asking() {
        let lists = [vec![], vec![host("example.org")], vec![host("example.com")]];
        for mode in [None, Some(Mode::Deny), Some(Mode::Ask), Some(Mode::Allow)] {
            for untrusted in [false, true] {
                for effect in [
                    Effect::Inside,
                    send_to("example.com"),
                    Effect::ChangeOutside,
                ] {
                    for allowed in &lists {
                        let labels = Labels {
                            private: true,
                            untrusted,
                        };
                        let stays = match &effect {
                            Effect::Inside => true,
                            Effect::SendOut { host } => allowed.contains(host),
                            Effect::ChangeOutside => false,
                        };
                        let decision = decide_for(effect.clone(), labels, mode, allowed);
                        assert!(stays || decision != Decision::Allow, "{mode:?} {effect:?}");
                    }
                }
            }
        }
    }
}
