use std::path::{Path, PathBuf};

use garita_core::ObjectId;
use garita_core::adapter::rebase;
use garita_core::config::Config;
use garita_core::report::{Finding, RunError, Scope, ScopeKind, Severity};

use super::Request;
use super::finding::{run_file_finding, run_finding};
use crate::git::{self, GitError};

const BASE_CANDIDATES: [&str; 5] = [
    "origin/HEAD",
    "origin/main",
    "origin/master",
    "main",
    "master",
];

/// The files a run covers, after any widening.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Resolved {
    pub kind: ScopeKind,
    pub files: Vec<String>,
    /// The base ref the change was measured against, when there is one.
    pub base: Option<String>,
    /// The files came from `--files`, not from git.
    pub explicit: bool,
    /// Files in the change that no longer exist in the working tree.
    pub removed: Vec<String>,
    pub findings: Vec<Finding>,
}

impl Resolved {
    pub fn report_scope(&self) -> Scope {
        Scope {
            kind: self.kind,
            files: Some(self.files.clone()),
            packages: None,
        }
    }

    /// Whether `{affected}` expands to `--affected`.
    pub fn affected(&self) -> bool {
        self.kind == ScopeKind::Affected && !self.explicit
    }
}

/// The run's scope; a bad `--files` is a usage error and a failed git command an environment one.
pub fn resolve(root: &Path, config: &Config, request: &Request) -> Result<Resolved, RunError> {
    let scope_error = |kind: fn(String) -> RunError| {
        move |e: String| kind(format!("could not compute the scope: {e}"))
    };
    let kind = config.trigger(request.trigger).scope;
    let mut resolved = match &request.files {
        Some(files) => Resolved {
            kind,
            files: explicit_files(files).map_err(scope_error(RunError::usage))?,
            base: None,
            explicit: true,
            removed: Vec::new(),
            findings: Vec::new(),
        },
        None => from_git(root, kind, request.base.as_deref())
            .map_err(|e| scope_error(RunError::environment)(e.to_string()))?,
    };
    if resolved.kind == ScopeKind::Staged && !resolved.explicit {
        let partly = git::partly_staged(root)
            .map_err(|e| scope_error(RunError::environment)(e.to_string()))?;
        resolved
            .findings
            .extend(partly.iter().map(|p| partly_staged(p)));
    }
    Ok(resolved)
}

fn explicit_files(files: &[String]) -> Result<Vec<String>, String> {
    let mut out: Vec<String> = Vec::new();
    for file in files {
        let normal = rebase("", file);
        let outside = normal.starts_with('/')
            || normal == "."
            || normal.split('/').any(|s| s == "..")
            || Path::new(file).is_absolute();
        if outside {
            return Err(format!(
                "--files {file}: name a file by its path inside the repository"
            ));
        }
        if !out.contains(&normal) {
            out.push(normal);
        }
    }
    Ok(out)
}

fn from_git(root: &Path, kind: ScopeKind, base: Option<&str>) -> Result<Resolved, GitError> {
    let resolved = |kind, files: Vec<PathBuf>, base| {
        let (present, removed) = existing(root, files);
        Resolved {
            kind,
            files: present,
            base,
            explicit: false,
            removed,
            findings: Vec::new(),
        }
    };
    match kind {
        ScopeKind::Staged => {
            let mut r = resolved(kind, git::staged_files(root)?, None);
            let deleted = git::staged_deletions(root)?;
            r.removed.extend(
                deleted
                    .iter()
                    .map(|f| f.to_string_lossy().replace('\\', "/")),
            );
            Ok(r)
        }
        ScopeKind::All => Ok(resolved(kind, git::all_files(root)?, None)),
        ScopeKind::Changed | ScopeKind::Affected => match changed(root, base)? {
            Ok((files, deleted, base, note)) => {
                let mut r = resolved(kind, files, Some(base));
                r.removed.extend(
                    deleted
                        .iter()
                        .map(|f| f.to_string_lossy().replace('\\', "/")),
                );
                r.findings.extend(note);
                Ok(r)
            }
            Err(why) => {
                let mut wide = resolved(ScopeKind::All, git::all_files(root)?, None);
                let message = format!(
                    "the {} scope cannot be computed ({why}), so this run covers all tracked files",
                    kind.as_str()
                );
                wide.findings
                    .push(run_finding(Severity::Info, "scope-widened", message));
                Ok(wide)
            }
        },
    }
}

type Changed = (Vec<PathBuf>, Vec<PathBuf>, String, Option<Finding>);

/// The changed and deleted files, the base they were measured against and any note about it, or why
/// there are none.
fn changed(root: &Path, base: Option<&str>) -> Result<Result<Changed, String>, GitError> {
    let BaseRef {
        name, merge_base, ..
    } = match merge_base(root, base)? {
        Ok(found) => found,
        Err(why) => return Ok(Err(why)),
    };
    let files = git::files_since(root, &merge_base)?;
    let deleted = git::deleted_since(root, &merge_base)?;
    let note = match base {
        Some(base) if equals_head(root, base)? => {
            let message =
                format!("the base `{base}` is HEAD's own commit, so the change set is empty");
            Some(run_finding(Severity::Info, "base-is-head", message))
        }
        _ => None,
    };
    Ok(Ok((files, deleted, name, note)))
}

/// A base ref as found: its name, the commit it named and that commit's merge base with HEAD.
pub(crate) struct BaseRef {
    pub name: String,
    pub tip: ObjectId,
    pub merge_base: ObjectId,
}

impl BaseRef {
    fn new(name: &str, (tip, merge_base): (ObjectId, ObjectId)) -> Self {
        Self {
            name: name.to_string(),
            tip,
            merge_base,
        }
    }
}

/// The base ref the `changed` scope measures against and its merge base with HEAD, or why
/// there is none: `base` when given, else the first usable candidate.
pub(crate) fn merge_base(
    root: &Path,
    base: Option<&str>,
) -> Result<Result<BaseRef, String>, GitError> {
    if let Some(base) = base {
        return match git::tip_and_merge_base(root, base) {
            Ok(found) => Ok(Ok(BaseRef::new(base, found))),
            Err(
                e @ (GitError::RefNotFound(_) | GitError::Shallow(_) | GitError::NoMergeBase(_)),
            ) => Ok(Err(e.to_string())),
            Err(e) => Err(e),
        };
    }
    let current = git::current_branch(root)?;
    let mut passed_over = Vec::new();
    for candidate in BASE_CANDIDATES {
        let local = !candidate.contains('/');
        if local && (current.as_deref() == Some(candidate) || equals_head(root, candidate)?) {
            passed_over.push(candidate);
            continue;
        }
        match git::tip_and_merge_base(root, candidate) {
            Ok(found) => return Ok(Ok(BaseRef::new(candidate, found))),
            Err(GitError::RefNotFound(_)) => {}
            Err(e @ (GitError::Shallow(_) | GitError::NoMergeBase(_))) => {
                return Ok(Err(e.to_string()));
            }
            Err(e) => return Err(e),
        }
    }
    let skipped = if passed_over.is_empty() {
        String::new()
    } else {
        format!(
            "; {} passed over because it is the checked-out branch or HEAD's own commit",
            passed_over.join(", ")
        )
    };
    Ok(Err(format!(
        "no base ref was found; tried {}{skipped}; pass --base",
        BASE_CANDIDATES.join(", ")
    )))
}

/// Why no base ref can be found for the `changed` and `affected` scopes, when none can.
pub(crate) fn base_unresolved(root: &Path) -> Result<Option<String>, GitError> {
    Ok(merge_base(root, None)?.err())
}

fn equals_head(root: &Path, rev: &str) -> Result<bool, GitError> {
    let head = git::resolve_commit(root, "HEAD")?;
    Ok(head.is_some() && git::resolve_commit(root, rev)? == head)
}

/// Files present in the working tree, and those deleted since they were staged or committed,
/// which are not checked.
fn existing(root: &Path, files: Vec<PathBuf>) -> (Vec<String>, Vec<String>) {
    let (present, removed): (Vec<PathBuf>, Vec<PathBuf>) =
        files.into_iter().partition(|f| root.join(f).is_file());
    let text = |f: PathBuf| f.to_string_lossy().replace('\\', "/");
    (
        present.into_iter().map(text).collect(),
        removed.into_iter().map(text).collect(),
    )
}

fn partly_staged(path: &Path) -> Finding {
    let file = path.to_string_lossy().replace('\\', "/");
    let message = format!(
        "{file} also has unstaged changes; garita checks the working file, so those changes are included"
    );
    run_file_finding(Severity::Warning, "partly-staged", Some(file), message)
}
