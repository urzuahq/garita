//! `garita policy`'s answer for each path asked: what a write to it needs before it lands (RFC-12
//! §1). The answer steers the session; the forge's required review is the boundary.

use serde::{Deserialize, Serialize};

use crate::glob;
use crate::report::{Finding, NextAction, Report, RunContext, RunStatus};
use crate::risk::BUILTIN_PROTECTED;
use crate::verdict::{Kind, SCHEMA, Whom};

/// The source an `ask` entry names in `whom`.
pub const SOURCE: &str = "garita";

/// The row of RFC-12's mode table that decided `kind`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Reason {
    NotCanonical,
    GitDir,
    Unreadable,
    BuiltInProtected,
    NeedsPerson,
    Ask,
    NotRead,
    NoPersonNeeded,
}

/// How a path's class was set.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum PathSource {
    Matched,
    Default,
    BaseUnreadable,
    NoPolicy,
    NotRead,
}

/// A pattern that set a path's class.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PolicyMatch {
    pub pattern: String,
    pub class: String,
    /// Whether only the folded match found it (RFC-12 §3).
    pub folded: bool,
}

/// One entry of agent-cli-kit RFC-7 §4's policy report; `class`, `source` and `matched_by` are
/// garita's own keys.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PathAnswer {
    pub path: String,
    pub kind: Kind,
    pub needs_person: bool,
    pub reason: Reason,
    /// Set exactly when `kind` is `ask`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub whom: Option<Vec<Whom>>,
    pub class: Option<String>,
    pub source: PathSource,
    pub matched_by: Vec<PolicyMatch>,
}

/// The report's `policy` key.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PolicyAnswer {
    pub schema: u32,
    pub base: String,
    pub person: Option<String>,
    pub paths: Vec<PathAnswer>,
}

impl PolicyAnswer {
    pub fn new(base: String, person: Option<String>, paths: Vec<PathAnswer>) -> Self {
        Self {
            schema: SCHEMA,
            base,
            person,
            paths,
        }
    }

    /// Whether any entry is other than `allow`, which makes the report block (RFC-7 §4).
    pub fn blocks(&self) -> bool {
        self.paths.iter().any(|p| p.kind != Kind::Allow)
    }

    /// The gate report that carries this answer: `fail`, blocking and exit 1 exactly when an entry
    /// is not `allow`.
    pub fn into_report(self, findings: Vec<Finding>) -> Report {
        let mut report = Report::from_run(RunContext::default(), Vec::new(), findings, None);
        report.status = if self.blocks() {
            RunStatus::Fail
        } else {
            RunStatus::Pass
        };
        report.blocking = report.status.blocking();
        report.examined = [("paths".to_string(), self.paths.len() as u64)].into();
        report.set_next(NextAction::NONE);
        report.policy = Some(self);
        report
    }
}

/// A path's class under the policy at the target ref.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Judged {
    /// The policy is broken: it does not parse, fails its schema or holds an unknown key.
    Unreadable,
    /// The policy could not be read: no commit, a missing object, or git failing.
    NotRead,
    NoPolicy,
    Class {
        class: String,
        source: PathSource,
        needs_person: bool,
        matched_by: Vec<PolicyMatch>,
    },
}

/// What garita found on disk and in the path's spelling, before any policy is read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Facts {
    /// Row 1: the path is canonical, and its components hold no link.
    pub canonical: bool,
    /// Row 2: a segment names the git dir, or the path is under a `.git` that is no submodule.
    pub git_dir: bool,
}

/// The first row of the mode table that applies decides. `session: ask` is not honoured yet,
/// so a path that needs a person is refused whatever its class's `session` says, and no entry
/// carries `whom`.
pub fn answer(path: &str, facts: Facts, judged: Judged) -> PathAnswer {
    let (class, source, needs_person, matched_by) = match judged {
        Judged::Unreadable => (None, PathSource::BaseUnreadable, true, Vec::new()),
        Judged::NotRead => (None, PathSource::NotRead, false, Vec::new()),
        Judged::NoPolicy => (None, PathSource::NoPolicy, false, Vec::new()),
        Judged::Class {
            class,
            source,
            needs_person,
            matched_by,
        } => (Some(class), source, needs_person, matched_by),
    };
    let reason = if !facts.canonical {
        Reason::NotCanonical
    } else if facts.git_dir {
        Reason::GitDir
    } else if source == PathSource::BaseUnreadable {
        Reason::Unreadable
    } else if builtin_protected(path) {
        Reason::BuiltInProtected
    } else if needs_person {
        Reason::NeedsPerson
    } else if source == PathSource::NotRead {
        Reason::NotRead
    } else {
        Reason::NoPersonNeeded
    };
    let kind = match reason {
        Reason::NoPersonNeeded | Reason::NotRead => Kind::Allow,
        _ => Kind::Refuse,
    };
    PathAnswer {
        path: path.to_string(),
        kind,
        needs_person,
        reason,
        whom: None,
        class,
        source,
        matched_by,
    }
}

/// Whether `path` is in the full built-in set. In session this is read before any policy and
/// ignores `risk.release_builtin`: RFC-9 §2a releases a pattern from the class a change is
/// judged at, not from RFC-12's refusal of a write in session (MILE-18).
pub fn builtin_protected(path: &str) -> bool {
    glob::Arm::BOTH.iter().any(|arm| {
        let path = glob::prepare(*arm, path);
        BUILTIN_PROTECTED
            .iter()
            .any(|p| glob::matches_prepared(p, &path))
    })
}

/// Relative, with no empty, `.` or `..` segment, and no `\` or NUL.
pub fn lexically_canonical(path: &str) -> bool {
    !path.is_empty()
        && !path.contains(['\\', '\0'])
        && path
            .split('/')
            .all(|s| !s.is_empty() && s != "." && s != "..")
}

/// Whether a segment names the git dir on HFS+, NTFS or with an 8.3 short name, as git's
/// `verify_path` judges it with `core.protectHFS` and `core.protectNTFS`.
pub fn names_git_dir(segment: &str) -> bool {
    let visible: String = segment
        .chars()
        .filter(|c| !hfs_ignored(*c))
        .collect::<String>()
        .to_lowercase();
    let stream = visible.split(':').next().unwrap_or_default();
    let name = stream.trim_end_matches(['.', ' ']);
    name == ".git" || name == "git~1"
}

/// The code points HFS+ drops when it compares names.
pub fn hfs_ignored(c: char) -> bool {
    matches!(c, '\u{200c}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{206a}'..='\u{206f}' | '\u{feff}')
}

#[cfg(test)]
mod tests {
    use super::*;

    const CANONICAL: Facts = Facts {
        canonical: true,
        git_dir: false,
    };

    fn class(needs_person: bool) -> Judged {
        Judged::Class {
            class: "c".into(),
            source: PathSource::Matched,
            needs_person,
            matched_by: Vec::new(),
        }
    }

    fn decided(path: &str, facts: Facts, judged: Judged) -> (Kind, Reason) {
        let a = answer(path, facts, judged);
        (a.kind, a.reason)
    }

    #[test]
    fn a_spelling_that_is_not_canonical_is_refused() {
        for path in [
            "", "/etc/x", "a//b", "a/", "./a", "a/./b", "a/../b", "..", "a\\b", "a\0b",
        ] {
            assert!(!lexically_canonical(path), "{path:?}");
        }
        for path in ["a", "a/b.c", ".agent/x", "a/.../b", "..a/b"] {
            assert!(lexically_canonical(path), "{path:?}");
        }
    }

    #[test]
    fn git_dir_spellings_for_hfs_ntfs_and_short_names_are_caught() {
        for segment in [
            ".git",
            ".GIT",
            ".Git",
            ".git.",
            ".git. . ",
            ".git::$INDEX_ALLOCATION",
            ".git:stream",
            "GIT~1",
            "git~1",
            ".g\u{200c}it",
            "\u{feff}.git",
            ".gi\u{202e}t",
            ".git\u{206f}",
        ] {
            assert!(names_git_dir(segment), "{segment:?}");
        }
        for segment in [".gitignore", ".github", "git", "git~2", ".git-x", "x.git"] {
            assert!(!names_git_dir(segment), "{segment:?}");
        }
    }

    #[test]
    fn rows_one_to_five_refuse_and_row_seven_allows() {
        let not_canonical = Facts {
            canonical: false,
            git_dir: true,
        };
        let git_dir = Facts {
            canonical: true,
            git_dir: true,
        };
        assert_eq!(
            decided("docs/a", not_canonical, class(false)),
            (Kind::Refuse, Reason::NotCanonical)
        );
        assert_eq!(
            decided("docs/a", git_dir, class(false)),
            (Kind::Refuse, Reason::GitDir)
        );
        assert_eq!(
            decided(".garita/config.yaml", CANONICAL, Judged::Unreadable),
            (Kind::Refuse, Reason::Unreadable)
        );
        assert_eq!(
            decided(".garita/config.yaml", CANONICAL, Judged::NoPolicy),
            (Kind::Refuse, Reason::BuiltInProtected)
        );
        assert_eq!(
            decided("src/a", CANONICAL, class(true)),
            (Kind::Refuse, Reason::NeedsPerson)
        );
        assert_eq!(
            decided("src/a", CANONICAL, class(false)),
            (Kind::Allow, Reason::NoPersonNeeded)
        );
        assert_eq!(
            decided("src/a", CANONICAL, Judged::NoPolicy),
            (Kind::Allow, Reason::NoPersonNeeded)
        );
    }

    #[test]
    fn the_report_blocks_and_exits_1_exactly_when_an_entry_is_not_allow() {
        let base = "5d41402abc4b2a76b9719d911017c592a3f0b2c1".to_string();
        let allow = answer("src/a", CANONICAL, class(false));
        let refuse = answer("src/b", CANONICAL, class(true));
        let report = |paths: Vec<PathAnswer>| {
            PolicyAnswer::new(base.clone(), Some("alice".into()), paths).into_report(Vec::new())
        };
        let all_allow = report(vec![allow.clone(), allow.clone()]);
        assert_eq!(
            (all_allow.status, all_allow.blocking, all_allow.exit_code()),
            (RunStatus::Pass, false, 0)
        );
        assert_eq!(all_allow.examined.get("paths"), Some(&2));
        let one_refuse = report(vec![allow.clone(), refuse]);
        assert_eq!(
            (
                one_refuse.status,
                one_refuse.blocking,
                one_refuse.exit_code()
            ),
            (RunStatus::Fail, true, 1)
        );
        let ask = PathAnswer {
            kind: Kind::Ask,
            ..allow.clone()
        };
        assert!(report(vec![allow, ask]).blocking);
        let policy = one_refuse.policy.unwrap();
        assert_eq!(
            (
                policy.schema,
                policy.base.as_str(),
                policy.person.as_deref()
            ),
            (1, base.as_str(), Some("alice"))
        );
        assert_eq!(one_refuse.next_action, None);
    }

    #[test]
    fn an_entry_names_kind_and_no_mode() {
        let json = serde_json::to_value(answer("src/a", CANONICAL, class(true))).unwrap();
        assert_eq!(json["kind"], "refuse");
        assert!(json.get("mode").is_none() && json.get("whom").is_none());
    }

    #[test]
    fn a_policy_not_read_allows_after_rows_one_two_and_four() {
        assert_eq!(
            decided("src/a", CANONICAL, Judged::NotRead),
            (Kind::Allow, Reason::NotRead)
        );
        assert_eq!(
            decided(".garita/config.yaml", CANONICAL, Judged::NotRead),
            (Kind::Refuse, Reason::BuiltInProtected)
        );
        let git_dir = Facts {
            canonical: true,
            git_dir: true,
        };
        assert_eq!(
            decided("src/a", git_dir, Judged::NotRead),
            (Kind::Refuse, Reason::GitDir)
        );
        let a = answer("src/a", CANONICAL, Judged::NotRead);
        assert_eq!(
            (a.class, a.source, a.needs_person),
            (None, PathSource::NotRead, false)
        );
        let json = serde_json::to_value(answer("src/a", CANONICAL, Judged::NotRead)).unwrap();
        assert_eq!(
            (json["reason"].as_str(), json["source"].as_str()),
            (Some("not-read"), Some("not-read"))
        );
    }

    #[test]
    fn an_unreadable_class_needs_a_person_and_has_no_class() {
        let a = answer("src/a", CANONICAL, Judged::Unreadable);
        assert_eq!(
            (a.class, a.source, a.needs_person),
            (None, PathSource::BaseUnreadable, true)
        );
    }
}
