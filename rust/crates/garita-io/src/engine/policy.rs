//! `garita policy`: the in-session query (RFC-12 §1, §4).

use std::cell::Cell;
use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::{Component, Path, PathBuf};
use std::time::{Duration, Instant};

use garita_core::ObjectId;
use garita_core::config::Config;
use garita_core::policy::{
    self, Facts, Judged, Mode, PathAnswer, PathSource, PolicyAnswer, PolicyMatch,
    lexically_canonical, names_git_dir,
};
use garita_core::report::{Report, RiskSource, RunContext, RunError, Severity};
use garita_core::risk::Touched;

use super::finding::run_finding;
use super::risk::{ChangeBase, policies, stricter};
use crate::config_file;
use crate::git::{self, GitError, Objects};

/// How long a query may take before it answers `not-run`.
pub const POLICY_TIMEOUT: Duration = Duration::from_secs(10);

/// The oldest git that honours `GIT_NO_LAZY_FETCH`.
const LEAST_GIT: (u32, u32) = (2, 45);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PolicyRequest {
    pub git_dir: PathBuf,
    pub work_tree: PathBuf,
    /// The work tree root's `<st_dev>:<st_ino>`, as the harness pinned it.
    pub root_id: String,
    /// The target branch's tip, as a full commit id.
    pub base: String,
    pub paths: Vec<String>,
    pub timeout: Duration,
}

pub(crate) fn query(request: &PolicyRequest) -> Report {
    let deadline = Instant::now() + request.timeout;
    match answer(request, deadline) {
        Ok((answer, why)) => {
            let findings = why
                .map(|why| {
                    let message = format!("every path needs a person, since {why}");
                    run_finding(Severity::Info, "policy-unreadable", message)
                })
                .into_iter()
                .collect();
            let mut report = Report::from_run(RunContext::default(), Vec::new(), findings, None);
            report.policy = Some(answer);
            report
        }
        Err(error) => Report::not_run(RunContext::default(), error),
    }
}

fn timed_out() -> RunError {
    RunError::environment(format!(
        "the query ran past its {}s limit",
        POLICY_TIMEOUT.as_secs()
    ))
}

fn in_time(deadline: Instant) -> Result<(), RunError> {
    if Instant::now() >= deadline {
        Err(timed_out())
    } else {
        Ok(())
    }
}

/// The answer, and why the policy could not be read when it could not.
fn answer(
    request: &PolicyRequest,
    deadline: Instant,
) -> Result<(PolicyAnswer, Option<String>), RunError> {
    in_time(deadline)?;
    let root_id = parse_root_id(&request.root_id)
        .ok_or_else(|| RunError::usage("--root-id is the work tree root's `<st_dev>:<st_ino>`"))?;
    let base: ObjectId = request.base.parse().map_err(|_| {
        RunError::usage("--base is the target branch's tip as a full commit id, never a ref name")
    })?;
    git_recent_enough()?;
    let read = read_policies(&request.git_dir, &base, deadline)?;
    let root_pinned = root_is_pinned(&request.work_tree, root_id);
    let mut found = Vec::with_capacity(request.paths.len());
    for path in &request.paths {
        in_time(deadline)?;
        found.push(inspect(
            root_pinned,
            &request.work_tree,
            path,
            &read,
            &base,
            deadline,
        )?);
    }
    refuse_unasked_links(&request.paths, &mut found);
    let mut paths: Vec<PathAnswer> = request
        .paths
        .iter()
        .zip(&found)
        .map(|(path, found)| policy::answer(path, found.facts, read.judge(path)))
        .collect();
    strictest_per_link_group(&found, &mut paths);
    let answer = PolicyAnswer {
        tip: base.as_str().to_string(),
        merge_base: read.merge_base.as_ref().map(|m| m.as_str().to_string()),
        paths,
    };
    Ok((answer, read.unreadable))
}

fn parse_root_id(text: &str) -> Option<(u64, u64)> {
    let (dev, ino) = text.split_once(':')?;
    Some((dev.parse().ok()?, ino.parse().ok()?))
}

fn git_recent_enough() -> Result<(), RunError> {
    let version = git::version().map_err(|e| RunError::environment(e.to_string()))?;
    let numbers: Vec<u32> = version
        .strip_prefix("git version ")
        .unwrap_or_default()
        .split(['.', ' '])
        .take(2)
        .map_while(|n| n.parse().ok())
        .collect();
    match numbers[..] {
        [major, minor] if (major, minor) >= LEAST_GIT => Ok(()),
        _ => Err(RunError::environment(format!(
            "`{version}` is older than git {}.{}, which may fetch a missing object",
            LEAST_GIT.0, LEAST_GIT.1
        ))),
    }
}

/// The policies at the merge base and the tip, and the object reader they came from.
struct Read {
    merge_base: Option<ObjectId>,
    policies: Option<(Config, Option<Config>)>,
    /// Why the class is unreadable; set exactly when it is.
    unreadable: Option<String>,
    objects: Option<Objects>,
}

impl Read {
    fn unreadable(why: String, objects: Option<Objects>) -> Self {
        Self {
            merge_base: None,
            policies: None,
            unreadable: Some(why),
            objects,
        }
    }

    fn judge(&self, path: &str) -> Judged {
        if self.unreadable.is_some() {
            return Judged::Unreadable;
        }
        let Some((base, tip)) = &self.policies else {
            return Judged::NoPolicy;
        };
        let one = |config: &Config| {
            let policy = config
                .risk
                .as_ref()
                .expect("policies keeps only a declared policy");
            policy.report(policy.match_change(&[Touched::path(path)]))
        };
        let mut risk = one(base);
        if let Some(tip) = tip {
            let order = tip
                .risk
                .as_ref()
                .expect("policies keeps only a declared policy");
            match stricter(order, one(tip), risk) {
                Ok(combined) => risk = combined,
                Err(_) => return Judged::Unreadable,
            }
        }
        let Some(class) = risk.class else {
            return Judged::Unreadable;
        };
        Judged::Class {
            class,
            source: match risk.source {
                RiskSource::Matched | RiskSource::Escalated => PathSource::Matched,
                RiskSource::Default => PathSource::Default,
                RiskSource::BaseUnreadable => PathSource::BaseUnreadable,
            },
            needs_person: risk.needs_person,
            matched_by: risk
                .matched_by
                .into_iter()
                .map(|m| PolicyMatch {
                    pattern: m.pattern,
                    class: m.class,
                    folded: false,
                })
                .collect(),
        }
    }
}

/// Reads the policies through a private git dir; only running out of time is an error, every
/// other failure leaves the class unreadable.
fn read_policies(git_dir: &Path, base: &ObjectId, deadline: Instant) -> Result<Read, RunError> {
    let pinned = match git::pinned(git_dir) {
        Ok(pinned) => pinned,
        Err(why) => return Ok(Read::unreadable(why, None)),
    };
    let format = if base.as_str().len() == 64 {
        "sha256"
    } else {
        "sha1"
    };
    let objects = match Objects::new(&pinned.objects, format) {
        Ok(objects) => objects,
        Err(e) => return Ok(Read::unreadable(e.to_string(), None)),
    };
    let Some(head) = pinned.head else {
        return Ok(Read::unreadable(
            "HEAD has no commit, so there is no merge base".into(),
            Some(objects),
        ));
    };
    let merge_base = match objects.merge_base(&head, base, deadline) {
        Ok(Some(merge_base)) => merge_base,
        Ok(None) => {
            let why = "HEAD shares no history with --base, so there is no merge base";
            return Ok(Read::unreadable(why.into(), Some(objects)));
        }
        Err(GitError::TimedOut(_)) => return Err(timed_out()),
        Err(e) => return Ok(Read::unreadable(e.to_string(), Some(objects))),
    };
    let late = Cell::new(false);
    let read = |commit: &ObjectId| match objects.file(commit, config_file::PATH, deadline) {
        Err(GitError::TimedOut(_)) => {
            late.set(true);
            Err("the query ran out of time".to_string())
        }
        other => other.map_err(|e| e.to_string()),
    };
    let at = ChangeBase {
        merge_base: merge_base.clone(),
        tip: Some(base.clone()),
    };
    let found = policies(&read, &at);
    if late.get() {
        return Err(timed_out());
    }
    let (policies, unreadable) = match found {
        Ok(policies) => (policies, None),
        Err(why) => (None, Some(why)),
    };
    Ok(Read {
        merge_base: Some(merge_base),
        policies,
        unreadable,
        objects: Some(objects),
    })
}

/// Absolute, the directory the harness pinned, and reached through no symbolic link.
fn root_is_pinned(work_tree: &Path, pinned: (u64, u64)) -> bool {
    let plain = work_tree
        .components()
        .all(|c| matches!(c, Component::RootDir | Component::Normal(_)));
    if !work_tree.is_absolute() || !plain {
        return false;
    }
    let root = fs::symlink_metadata(work_tree)
        .ok()
        .filter(fs::Metadata::is_dir)
        .and_then(|m| identity(&m));
    if root.map(|(dev, ino, _)| (dev, ino)) != Some(pinned) {
        return false;
    }
    work_tree
        .ancestors()
        .all(|a| fs::symlink_metadata(a).is_ok_and(|m| !m.file_type().is_symlink()))
}

#[cfg(unix)]
fn identity(meta: &fs::Metadata) -> Option<(u64, u64, u64)> {
    use std::os::unix::fs::MetadataExt;
    Some((meta.dev(), meta.ino(), meta.nlink()))
}

#[cfg(not(unix))]
fn identity(_: &fs::Metadata) -> Option<(u64, u64, u64)> {
    None
}

/// What a path's spelling and the disk say, and the file it names when one exists.
struct Found {
    facts: Facts,
    file: Option<(u64, u64, u64)>,
}

fn inspect(
    root_pinned: bool,
    root: &Path,
    path: &str,
    read: &Read,
    tip: &ObjectId,
    deadline: Instant,
) -> Result<Found, RunError> {
    let refused = |git_dir| Found {
        facts: Facts {
            canonical: false,
            git_dir,
        },
        file: None,
    };
    let git_dir = path.split('/').any(names_git_dir);
    if !root_pinned || !lexically_canonical(path) {
        return Ok(refused(git_dir));
    }
    let segments: Vec<&str> = path.split('/').collect();
    let mut at = root.to_path_buf();
    let mut nested_git = false;
    let mut file = None;
    for (i, segment) in segments.iter().enumerate() {
        at.push(segment);
        let meta = match fs::symlink_metadata(&at) {
            Ok(meta) => meta,
            Err(e) if e.kind() == io::ErrorKind::NotFound => break,
            Err(_) => return Ok(refused(git_dir)),
        };
        if meta.file_type().is_symlink() {
            return Ok(refused(git_dir));
        }
        let last = i + 1 == segments.len();
        if last {
            if !meta.is_dir() {
                match identity(&meta) {
                    Some(id) => file = Some(id),
                    None => return Ok(refused(git_dir)),
                }
            }
            break;
        }
        if !meta.is_dir() {
            break;
        }
        if !git_dir && fs::symlink_metadata(at.join(".git")).is_ok() {
            let dir = segments[..=i].join("/");
            nested_git |= !is_submodule(read, tip, &dir, deadline)?;
        }
    }
    Ok(Found {
        facts: Facts {
            canonical: true,
            git_dir: git_dir || nested_git,
        },
        file,
    })
}

fn is_submodule(
    read: &Read,
    tip: &ObjectId,
    dir: &str,
    deadline: Instant,
) -> Result<bool, RunError> {
    let Some(objects) = &read.objects else {
        return Ok(false);
    };
    match objects.gitlink(tip, dir, deadline) {
        Ok(found) => Ok(found),
        Err(GitError::TimedOut(_)) => Err(timed_out()),
        Err(_) => Ok(false),
    }
}

/// Refuses a file with more hard links than the distinct paths asked for it.
fn refuse_unasked_links(paths: &[String], found: &mut [Found]) {
    let mut asked: BTreeMap<(u64, u64), Vec<&str>> = BTreeMap::new();
    for (path, found) in paths.iter().zip(found.iter()) {
        if let Some((dev, ino, _)) = found.file {
            let names = asked.entry((dev, ino)).or_default();
            if !names.contains(&path.as_str()) {
                names.push(path);
            }
        }
    }
    for found in found.iter_mut() {
        if let Some((dev, ino, links)) = found.file {
            let named = asked.get(&(dev, ino)).map_or(0, Vec::len) as u64;
            if links > named {
                found.facts.canonical = false;
            }
        }
    }
}

/// Gives every path naming one file the strictest answer among them, since a write through any
/// of them lands in all.
fn strictest_per_link_group(found: &[Found], paths: &mut [PathAnswer]) {
    let rank = |mode: Mode| match mode {
        Mode::Allow => 0,
        Mode::Ask => 1,
        Mode::Refuse => 2,
    };
    let mut strictest: BTreeMap<(u64, u64), usize> = BTreeMap::new();
    for (i, found) in found.iter().enumerate() {
        if let Some((dev, ino, _)) = found.file {
            let held = strictest.entry((dev, ino)).or_insert(i);
            if rank(paths[i].mode) > rank(paths[*held].mode) {
                *held = i;
            }
        }
    }
    for (i, found) in found.iter().enumerate() {
        if let Some((dev, ino, _)) = found.file {
            let held = strictest[&(dev, ino)];
            if held != i {
                paths[i].mode = paths[held].mode;
                paths[i].reason = paths[held].reason;
                paths[i].needs_person |= paths[held].needs_person;
            }
        }
    }
}
