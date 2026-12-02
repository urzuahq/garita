//! `garita policy`'s answer for each path asked: what a write to it needs before it lands (RFC-12
//! §1).

use serde::{Deserialize, Serialize};

use crate::glob;
use crate::risk::BUILTIN_PROTECTED;

/// What the harness does before the write.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Mode {
    Allow,
    Ask,
    Refuse,
}

/// The row of RFC-12's mode table that decided `mode`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Reason {
    NotCanonical,
    GitDir,
    Unreadable,
    BuiltInProtected,
    NeedsPerson,
    Ask,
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
}

/// A pattern that set a path's class.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PolicyMatch {
    pub pattern: String,
    pub class: String,
    /// Whether the entry came from the folded match; always false while the matcher is exact.
    pub folded: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PathAnswer {
    pub path: String,
    pub class: Option<String>,
    pub source: PathSource,
    pub needs_person: bool,
    pub mode: Mode,
    pub reason: Reason,
    pub matched_by: Vec<PolicyMatch>,
}

/// The report's `policy` key.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PolicyAnswer {
    pub tip: String,
    pub merge_base: Option<String>,
    pub paths: Vec<PathAnswer>,
}

/// A path's class under the two policies combined.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Judged {
    Unreadable,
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
    /// Row 1: the path is canonical, its components hold no link, and the root is the pinned one.
    pub canonical: bool,
    /// Row 2: a segment names the git dir, or the path is under a `.git` that is no submodule.
    pub git_dir: bool,
}

/// The first row of the mode table that applies decides. `session: ask` is not honoured yet,
/// so a path that needs a person is refused whatever its class's `session` says.
pub fn answer(path: &str, facts: Facts, judged: Judged) -> PathAnswer {
    let (class, source, needs_person, matched_by) = match judged {
        Judged::Unreadable => (None, PathSource::BaseUnreadable, true, Vec::new()),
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
    } else {
        Reason::NoPersonNeeded
    };
    let mode = match reason {
        Reason::NoPersonNeeded => Mode::Allow,
        _ => Mode::Refuse,
    };
    PathAnswer {
        path: path.to_string(),
        class,
        source,
        needs_person,
        mode,
        reason,
        matched_by,
    }
}

pub fn builtin_protected(path: &str) -> bool {
    BUILTIN_PROTECTED.iter().any(|p| glob::matches(p, path))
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
fn hfs_ignored(c: char) -> bool {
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

    fn decided(path: &str, facts: Facts, judged: Judged) -> (Mode, Reason) {
        let a = answer(path, facts, judged);
        (a.mode, a.reason)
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
            (Mode::Refuse, Reason::NotCanonical)
        );
        assert_eq!(
            decided("docs/a", git_dir, class(false)),
            (Mode::Refuse, Reason::GitDir)
        );
        assert_eq!(
            decided(".garita/config.yaml", CANONICAL, Judged::Unreadable),
            (Mode::Refuse, Reason::Unreadable)
        );
        assert_eq!(
            decided(".garita/config.yaml", CANONICAL, Judged::NoPolicy),
            (Mode::Refuse, Reason::BuiltInProtected)
        );
        assert_eq!(
            decided("src/a", CANONICAL, class(true)),
            (Mode::Refuse, Reason::NeedsPerson)
        );
        assert_eq!(
            decided("src/a", CANONICAL, class(false)),
            (Mode::Allow, Reason::NoPersonNeeded)
        );
        assert_eq!(
            decided("src/a", CANONICAL, Judged::NoPolicy),
            (Mode::Allow, Reason::NoPersonNeeded)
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
