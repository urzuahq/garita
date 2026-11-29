//! The escalation pass: an escalation's builtin run on the change while its class is judged (RFC-7 §2).

use std::path::Path;
use std::sync::mpsc::{self, RecvTimeoutError};
use std::thread;
use std::time::Duration;

use garita_core::ObjectId;
use garita_core::risk::{Escalated, Escalation, RiskPolicy, Touched};
use garita_core::weakening::{Change, Settings, Weakening, examine, unavailable};

use super::finding::seconds;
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
    let work = move || weaken(&root, &merge_base, staged, &paths, &settings);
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

fn weaken(
    root: &Path,
    merge_base: &ObjectId,
    staged: bool,
    paths: &[String],
    settings: &Settings,
) -> Result<Vec<Weakening>, String> {
    let changed = git::numstat(root, merge_base, staged, paths).map_err(|e| e.to_string())?;
    let mut found = Vec::new();
    for (path, binary) in changed {
        if binary {
            found.extend(examine(settings, &path, Change::Binary));
            continue;
        }
        let patch = git::patch(root, merge_base, staged, &path).map_err(|e| e.to_string())?;
        found.extend(examine(settings, &path, Change::Patch(&patch)));
    }
    Ok(found)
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
