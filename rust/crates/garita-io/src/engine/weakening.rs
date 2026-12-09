//! The escalation pass: an escalation's builtin run on the change while its class is judged (RFC-7 §2).

use std::path::Path;
use std::sync::mpsc::{self, RecvTimeoutError};
use std::thread;
use std::time::{Duration, Instant};

use garita_core::ObjectId;
use garita_core::report::{Finding, Trigger};
use garita_core::risk::{Escalated, Escalation, RiskPolicy, Touched};
use garita_core::weakening::{Change, Settings, Weakening, examine, unavailable};

use super::builtin::{Found, Job, Stop};
use super::finding::seconds;
use super::risk;
use super::scope;
use crate::git;

/// Every escalation's findings on the change, each run with its own settings and timeout.
pub(crate) fn escalations(
    root: &Path,
    merge_base: &ObjectId,
    staged: bool,
    touched: &[Touched],
    policy: &RiskPolicy,
) -> Vec<Escalated> {
    let mut found = Vec::new();
    for (entry, escalation) in policy.escalate.iter().enumerate() {
        let weakenings = pass(root, merge_base, staged, touched, escalation);
        found.extend(
            weakenings
                .into_iter()
                .map(|weakening| Escalated { entry, weakening }),
        );
    }
    found
}

/// One escalation's findings; a pass that fails or runs past its timeout is `unavailable`.
fn pass(
    root: &Path,
    merge_base: &ObjectId,
    staged: bool,
    touched: &[Touched],
    escalation: &Escalation,
) -> Vec<Weakening> {
    let paths = read_paths(&escalation.settings, touched);
    if paths.is_empty() {
        return Vec::new();
    }
    let root = root.to_path_buf();
    let merge_base = merge_base.clone();
    let settings = escalation.settings.clone();
    let deadline = Instant::now() + escalation.timeout;
    let work = move || {
        let at = At {
            root: &root,
            merge_base: &merge_base,
            staged,
            deadline,
        };
        weaken(&at, &paths, &settings).map(|(found, _)| found)
    };
    match within(escalation.timeout, work) {
        Ok(Ok(found)) => found,
        Ok(Err(why)) | Err(why) => vec![unavailable(&why)],
    }
}

/// The touched paths the settings read, by old and new name, each once.
fn read_paths(settings: &Settings, touched: &[Touched]) -> Vec<String> {
    let mut paths: Vec<String> = Vec::new();
    for path in touched
        .iter()
        .flat_map(|t| t.from.iter().chain(std::iter::once(&t.path)))
    {
        if settings.reads(path) && !paths.contains(path) {
            paths.push(path.clone());
        }
    }
    paths
}

/// Where and until when the pass runs git.
struct At<'a> {
    root: &'a Path,
    merge_base: &'a ObjectId,
    staged: bool,
    deadline: Instant,
}

/// What the change does to each file the settings read, and how many it read. A path the class
/// was matched on that the pass's own diff does not list fails closed, since the pass cannot say
/// it was not weakened.
fn weaken(
    at: &At<'_>,
    touched: &[String],
    settings: &Settings,
) -> Result<(Vec<Weakening>, Vec<String>), String> {
    let fail = |e: git::GitError| e.to_string();
    let changed = git::raw_changes(at.root, at.merge_base, at.staged, at.deadline).map_err(fail)?;
    let read: Vec<&git::DiffPath> = changed.iter().filter(|c| settings.reads(&c.name)).collect();
    if let Some(missing) = touched.iter().find(|t| !read.iter().any(|c| &c.name == *t)) {
        return Err(format!(
            "{missing} changed, but the pass's diff does not list it"
        ));
    }
    let names: Vec<String> = read.iter().map(|c| c.name.clone()).collect();
    let mut found = Vec::new();
    let mut text = Vec::new();
    for path in read {
        if path.gitlink {
            found.extend(examine(settings, &path.name, Change::Gitlink));
        } else {
            text.push(path);
        }
    }
    if text.is_empty() {
        return Ok((found, names));
    }
    let bytes: Vec<&[u8]> = text.iter().map(|p| p.bytes.as_slice()).collect();
    let stats =
        git::numstat(at.root, at.merge_base, at.staged, &bytes, at.deadline).map_err(fail)?;
    for path in text {
        let Some((_, binary)) = stats.iter().find(|(b, _)| *b == path.bytes) else {
            return Err(format!(
                "{} changed, but git reports no change to it",
                path.name
            ));
        };
        if *binary {
            found.extend(examine(settings, &path.name, Change::Binary));
            continue;
        }
        let patch = git::patch(at.root, at.merge_base, at.staged, &path.bytes, at.deadline)
            .map_err(fail)?;
        found.extend(examine(settings, &path.name, Change::Patch(&patch)));
    }
    Ok((found, names))
}

/// A `test-weakening` check: the escalation's pass with the check's own settings and timeout,
/// its findings carried by the check. With no merge base to compare with it cannot run.
pub(crate) fn check(job: &Job<'_>, settings: &Settings, deadline: Instant) -> Result<Found, Stop> {
    let staged = job.trigger == Trigger::Commit;
    let merge_base =
        risk::change_base(job.root, job.base, staged, scope::Fallback::at(job.trigger))
            .map_err(|no| {
                Stop::environment(format!(
                    "there is no merge base to compare the tests with: {}",
                    no.why()
                ))
            })?
            .merge_base;
    let root = job.root.to_path_buf();
    let tree = job.tree.clone();
    let owned = settings.clone();
    let work = move || {
        let at = At {
            root: &root,
            merge_base: &merge_base,
            staged,
            deadline,
        };
        let (found, mut read) = weaken(&at, &[], &owned)?;
        read.extend(read_in_tree(&at, &tree, &owned)?);
        read.sort();
        read.dedup();
        Ok::<_, String>((found, read.len()))
    };
    let remaining = deadline.saturating_duration_since(Instant::now());
    let (found, read) = match within(remaining, work) {
        Ok(Ok(done)) => done,
        Ok(Err(_)) | Err(_) if Instant::now() >= deadline => return Err(Stop::TimedOut),
        Ok(Err(why)) | Err(why) => {
            return Err(Stop::environment(format!("the pass could not run: {why}")));
        }
    };
    let mut findings: Vec<Finding> = Vec::new();
    for f in found
        .iter()
        .map(|w| w.tool_finding().into_finding(&job.check.name))
    {
        if !findings.contains(&f) {
            findings.push(f);
        }
    }
    let no_op = (read == 0).then(|| {
        format!(
            "{} read nothing: no file in the tree or the change matches `tests` or `expected`",
            job.check.name
        )
    });
    Ok(Found {
        findings,
        examined: Some(u64::try_from(read).unwrap_or(u64::MAX)),
        no_op,
        ..Found::default()
    })
}

/// The paths of `tree` the settings read; a path that is not UTF-8 matches no glob.
fn read_in_tree(at: &At<'_>, tree: &ObjectId, settings: &Settings) -> Result<Vec<String>, String> {
    let entries = git::ls_tree(at.root, tree, at.deadline).map_err(|e| e.to_string())?;
    Ok(entries
        .iter()
        .filter_map(|e| std::str::from_utf8(&e.path).ok())
        .filter(|p| settings.reads(p))
        .map(str::to_string)
        .collect())
}

/// `work`'s result, or why there is none: it ran past `timeout` or panicked.
fn within<T: Send + 'static>(
    timeout: Duration,
    work: impl FnOnce() -> T + Send + 'static,
) -> Result<T, String> {
    let (tx, rx) = mpsc::channel();
    thread::Builder::new()
        .name("garita-escalation".into())
        .spawn(move || {
            let _ = tx.send(work());
        })
        .map_err(|e| format!("could not start it: {e}"))?;
    match rx.recv_timeout(timeout) {
        Ok(value) => Ok(value),
        Err(RecvTimeoutError::Timeout) => {
            Err(format!("it ran past its timeout of {}", seconds(timeout)))
        }
        Err(RecvTimeoutError::Disconnected) => Err("it stopped before it finished".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn work_past_its_timeout_is_abandoned() {
        let (release, wait) = mpsc::channel::<()>();
        let got = within(Duration::from_millis(50), move || wait.recv().is_ok());
        assert_eq!(got, Err("it ran past its timeout of 50ms".to_string()));
        drop(release);
    }

    #[test]
    fn work_that_panics_has_no_result() {
        let got: Result<(), String> = within(Duration::from_secs(60), || panic!("boom"));
        assert_eq!(got, Err("it stopped before it finished".to_string()));
    }

    #[test]
    fn work_within_its_timeout_returns() {
        assert_eq!(within(Duration::from_secs(60), || 7), Ok(7));
    }
}
