use std::path::{Path, PathBuf};

use garita_core::ObjectId;
use garita_core::adapter::rebase;
use garita_core::config::Config;
use garita_core::report::{Finding, RunError, Scope, ScopeKind, Severity, Trigger};

use super::Request;
use super::finding::{run_file_finding, run_finding};
use crate::git::{self, GitError};

/// Each fallback base by the short name messages show and the full ref resolved, so a tag or local
/// branch that shares a short name cannot stand in for it.
const BASE_CANDIDATES: [Candidate; 5] = [
    Candidate::new("origin/HEAD", "refs/remotes/origin/HEAD", false),
    Candidate::new("origin/main", "refs/remotes/origin/main", false),
    Candidate::new("origin/master", "refs/remotes/origin/master", false),
    Candidate::new("main", "refs/heads/main", true),
    Candidate::new("master", "refs/heads/master", true),
];

#[derive(Debug, Clone, Copy)]
struct Candidate {
    name: &'static str,
    full: &'static str,
    local: bool,
}

impl Candidate {
    const fn new(name: &'static str, full: &'static str, local: bool) -> Self {
        Self { name, full, local }
    }
}

/// The base refs a run may fall back on when no `--base` is given.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Fallback {
    Any,
    /// Remote-tracking refs only, which the checkout fetched rather than whatever local branch the
    /// job left behind.
    Remote,
}

impl Fallback {
    pub fn at(trigger: Trigger) -> Self {
        if trigger == Trigger::Ci {
            Self::Remote
        } else {
            Self::Any
        }
    }

    fn candidates(self) -> impl Iterator<Item = Candidate> {
        BASE_CANDIDATES
            .into_iter()
            .filter(move |c| self == Self::Any || !c.local)
    }

    fn tried(self) -> String {
        let names: Vec<&str> = self.candidates().map(|c| c.name).collect();
        names.join(", ")
    }
}

/// The files a run covers, after any widening.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Resolved {
    pub kind: ScopeKind,
    pub files: Vec<String>,
    /// The base ref the change was measured against, when there is one.
    pub base: Option<String>,
    /// The files came from `--files`, not from git.
    pub explicit: bool,
    /// Files in the change that no longer exist in the working tree, or changed type.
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

/// The run's scope, measured from `measured` when the class was judged against a base ref, since
/// the ref can move between two reads. A bad `--files` is a usage error and a failed git command an
/// environment one.
pub(crate) fn resolve(
    root: &Path,
    config: &Config,
    request: &Request,
    measured: Option<BaseRef>,
) -> Result<Resolved, RunError> {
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
        None => from_git(
            root,
            kind,
            request.base.as_deref(),
            Fallback::at(request.trigger),
            measured,
        )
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

fn from_git(
    root: &Path,
    kind: ScopeKind,
    base: Option<&str>,
    fallback: Fallback,
    measured: Option<BaseRef>,
) -> Result<Resolved, GitError> {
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
            let deleted = git::staged_removals(root)?;
            r.removed.extend(
                deleted
                    .iter()
                    .map(|f| f.to_string_lossy().replace('\\', "/")),
            );
            Ok(r)
        }
        ScopeKind::All => Ok(resolved(kind, git::all_files(root)?, None)),
        ScopeKind::Changed | ScopeKind::Affected => {
            match changed(root, base, fallback, measured)? {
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
            }
        }
    }
}

type Changed = (Vec<PathBuf>, Vec<PathBuf>, String, Option<Finding>);

/// The changed and deleted files, the base they were measured against and any note about it, or why
/// there are none.
fn changed(
    root: &Path,
    base: Option<&str>,
    fallback: Fallback,
    measured: Option<BaseRef>,
) -> Result<Result<Changed, String>, GitError> {
    let found = match measured {
        Some(found) => Ok(found),
        None => merge_base(root, base, fallback)?,
    };
    let BaseRef {
        name,
        tip,
        merge_base,
        ..
    } = match found {
        Ok(found) => found,
        Err(why) => return Ok(Err(why)),
    };
    let files = git::files_since(root, &merge_base)?;
    let deleted = git::removed_since(root, &merge_base)?;
    let note = match base {
        Some(base) if git::resolve_commit(root, "HEAD")? == Some(tip) => {
            let message =
                format!("the base `{base}` is HEAD's own commit, so the change set is empty");
            Some(run_finding(Severity::Info, "base-is-head", message))
        }
        _ => None,
    };
    Ok(Ok((files, deleted, name, note)))
}

/// A base ref as found: its name, the commit it named and that commit's merge base with HEAD.
#[derive(Debug, Clone)]
pub(crate) struct BaseRef {
    pub name: String,
    pub tip: ObjectId,
    pub merge_base: ObjectId,
    /// A local branch was fallen back on, with no `--base` given.
    pub local: bool,
}

impl BaseRef {
    fn new(name: &str, (tip, merge_base): (ObjectId, ObjectId), local: bool) -> Self {
        Self {
            name: name.to_string(),
            tip,
            merge_base,
            local,
        }
    }
}

/// The base ref the `changed` scope measures against and its merge base with HEAD, or why
/// there is none: `base` when given, else the first usable candidate `fallback` allows.
pub(crate) fn merge_base(
    root: &Path,
    base: Option<&str>,
    fallback: Fallback,
) -> Result<Result<BaseRef, String>, GitError> {
    if let Some(base) = base {
        return match git::tip_and_merge_base(root, base) {
            Ok(found) => Ok(Ok(BaseRef::new(base, found, false))),
            Err(
                e @ (GitError::RefNotFound(_) | GitError::Shallow(_) | GitError::NoMergeBase(_)),
            ) => Ok(Err(e.to_string())),
            Err(e) => Err(e),
        };
    }
    let current = git::current_branch(root)?;
    let mut passed_over = Vec::new();
    for Candidate { name, full, local } in fallback.candidates() {
        if local && (current.as_deref() == Some(name) || equals_head(root, full)?) {
            passed_over.push(name);
            continue;
        }
        match git::tip_and_merge_base(root, full) {
            Ok(found) => return Ok(Ok(BaseRef::new(name, found, local))),
            Err(GitError::RefNotFound(_)) => {}
            Err(GitError::Shallow(_)) => {
                return Ok(Err(GitError::Shallow(name.into()).to_string()));
            }
            Err(GitError::NoMergeBase(_)) => {
                return Ok(Err(GitError::NoMergeBase(name.into()).to_string()));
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
        fallback.tried()
    )))
}

/// The first base candidate that names a commit, with that commit.
pub(crate) fn first_candidate(root: &Path) -> Result<Option<(String, ObjectId)>, GitError> {
    for candidate in Fallback::Any.candidates() {
        if let Some(tip) = git::resolve_commit(root, candidate.full)? {
            return Ok(Some((candidate.name.to_string(), tip)));
        }
    }
    Ok(None)
}

/// Why no base ref can be found for the `changed` and `affected` scopes at the commit and push
/// triggers, when none can.
pub(crate) fn base_unresolved(root: &Path) -> Result<Option<String>, GitError> {
    Ok(merge_base(root, None, Fallback::Any)?.err())
}

/// Whether the remote's default branch cannot be told: `origin/main` and `origin/master` name
/// different commits, and `origin/HEAD` does not name a third branch. git does not move
/// `origin/HEAD` on fetch, so after a rename it still names the old one.
fn default_unclear(root: &Path) -> Result<bool, GitError> {
    const EITHER: [&str; 2] = ["refs/remotes/origin/main", "refs/remotes/origin/master"];
    let (Some(main), Some(master)) = (
        git::resolve_commit(root, EITHER[0])?,
        git::resolve_commit(root, EITHER[1])?,
    ) else {
        return Ok(false);
    };
    let head = git::symbolic_ref(root, "refs/remotes/origin/HEAD")?;
    Ok(main != master && head.is_none_or(|head| EITHER.contains(&head.as_str())))
}

/// Why a `ci` run with no `--base` cannot go on, when it cannot: the repository has a commit but
/// no remote-tracking candidate names one, and a local branch is whatever the job left behind; or
/// the default branch cannot be told.
pub(crate) fn remote_base_missing(root: &Path) -> Result<Option<String>, GitError> {
    if !git::has_commits(root)? {
        return Ok(None);
    }
    if default_unclear(root)? {
        return Ok(Some(
            "origin/main and origin/master name different commits and no --base was given, so \
             which one the change targets is unclear; pass --base origin/<target branch>"
                .to_string(),
        ));
    }
    for candidate in Fallback::Remote.candidates() {
        if git::resolve_commit(root, candidate.full)?.is_some() {
            return Ok(None);
        }
    }
    Ok(Some(format!(
        "the ci trigger measures the change only against a ref fetched from the remote, and none \
         of {} names a commit here; pass --base origin/<target branch>",
        Fallback::Remote.tried()
    )))
}

/// The finding that a run fell back on a local branch as its base.
pub(crate) fn local_base(name: &str) -> Finding {
    let message = format!(
        "no --base was given and no remote-tracking ref names a commit, so the change is measured \
         against the local branch `{name}`; pass --base to measure it against another ref"
    );
    run_finding(Severity::Info, "base-local", message)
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

#[cfg(test)]
mod tests {
    use std::fs;
    use std::process::Command;

    use super::*;

    struct Dir(PathBuf);

    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn git(dir: &Path, args: &[&str]) {
        let status = Command::new("git")
            .arg("-C")
            .arg(dir)
            .args(["-c", "user.name=t", "-c", "user.email=t@example.com"])
            .args(args)
            .status()
            .unwrap();
        assert!(status.success(), "git {args:?}");
    }

    fn commit(dir: &Path, file: &str) {
        fs::write(dir.join(file), file).unwrap();
        git(dir, &["add", "-A"]);
        git(dir, &["commit", "-q", "-m", file]);
    }

    #[test]
    fn the_scope_is_measured_from_the_base_as_first_read_when_the_ref_moves() {
        let tmp =
            Dir(std::env::temp_dir().join(format!("garita-scope-{}", crate::clock::run_id())));
        let r = tmp.0.as_path();
        fs::create_dir_all(r).unwrap();
        git(r, &["init", "-q", "-b", "main"]);
        commit(r, "base");
        git(r, &["switch", "-q", "-c", "feature"]);
        commit(r, "one");
        commit(r, "two");
        let base = Some("main");
        let first = merge_base(r, base, Fallback::Any).unwrap().unwrap();
        git(r, &["branch", "-q", "-f", "main", "HEAD"]);

        let files = |measured| {
            let (files, _, _, note) = changed(r, base, Fallback::Any, measured).unwrap().unwrap();
            (files, note.is_some())
        };
        let want = vec![PathBuf::from("one"), PathBuf::from("two")];
        assert_eq!(files(Some(first)), (want, false));
        assert_eq!(files(None), (Vec::new(), true));
    }
}
