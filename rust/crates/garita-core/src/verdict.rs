//! The shapes agent-cli-kit RFC-7 §1 fixes for an answer to a harness: the three kinds, who may
//! answer an `ask`, and a cause.

use serde::{Deserialize, Serialize};

/// The version of each RFC-7 object garita prints.
pub const SCHEMA: u32 = 1;

/// What the harness does with a write, ordered `allow` < `ask` < `refuse`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Kind {
    Allow,
    Ask,
    Refuse,
}

/// A group a member of which must answer an `ask`; a null `group` is any person attached to the
/// session.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Whom {
    pub group: Option<String>,
    pub source: String,
}

/// What raised an `ask`, or a reason for a `refuse`; a null `path` counts against every path.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Cause {
    pub rule: String,
    pub path: Option<String>,
    pub message: String,
}

/// A path a verdict covers, with the sha256 of the bytes judged.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Bound {
    pub path: String,
    pub sha256: String,
}

/// A finding's `needs` (RFC-7 §6): the group whose approval a change needs, its members, and the
/// commit whose authority table gave them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Needs {
    pub group: String,
    pub logins: Vec<String>,
    pub resolved_at: String,
}

/// One answer for a whole judge call (RFC-7 §1).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Verdict {
    pub schema: u32,
    pub kind: Kind,
    pub bound: Vec<Bound>,
    pub base: String,
    pub person: Option<String>,
    pub whom: Vec<Whom>,
    pub why: Vec<Cause>,
    pub reasons: Vec<Cause>,
}

impl Verdict {
    /// Whether `whom`, `why`, `reasons` and `person` agree with `kind` as RFC-7 §2 requires.
    pub fn well_formed(&self) -> bool {
        match self.kind {
            Kind::Allow => self.whom.is_empty() && self.why.is_empty() && self.reasons.is_empty(),
            Kind::Ask => {
                self.person.is_some()
                    && !self.whom.is_empty()
                    && !self.why.is_empty()
                    && self.reasons.is_empty()
            }
            Kind::Refuse => self.whom.is_empty() && self.why.is_empty() && !self.reasons.is_empty(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cause() -> Cause {
        Cause {
            rule: "garita/needs-person".into(),
            path: None,
            message: "m".into(),
        }
    }

    fn verdict(kind: Kind) -> Verdict {
        Verdict {
            schema: SCHEMA,
            kind,
            bound: Vec::new(),
            base: "5d41402abc4b2a76b9719d911017c592a3f0b2c1".into(),
            person: None,
            whom: Vec::new(),
            why: Vec::new(),
            reasons: Vec::new(),
        }
    }

    #[test]
    fn kinds_are_ordered_allow_ask_refuse() {
        assert!(Kind::Allow < Kind::Ask && Kind::Ask < Kind::Refuse);
        assert_eq!(serde_json::to_string(&Kind::Refuse).unwrap(), "\"refuse\"");
    }

    #[test]
    fn each_kind_holds_only_the_lists_rfc_7_allows() {
        assert!(verdict(Kind::Allow).well_formed());
        assert!(!verdict(Kind::Refuse).well_formed());
        assert!(
            Verdict {
                reasons: vec![cause()],
                ..verdict(Kind::Refuse)
            }
            .well_formed()
        );
        let ask = Verdict {
            whom: vec![Whom {
                group: None,
                source: "garita".into(),
            }],
            why: vec![cause()],
            ..verdict(Kind::Ask)
        };
        assert!(!ask.well_formed(), "an ask with no person");
        assert!(
            Verdict {
                person: Some("alice".into()),
                ..ask
            }
            .well_formed()
        );
    }
}
