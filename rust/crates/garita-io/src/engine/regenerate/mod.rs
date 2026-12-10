//! The `regenerated` builtin as a check: the tree extracted from git objects into a temporary
//! directory, its generated files deleted, the generator run there and what it wrote compared
//! with what is committed (RFC-8 §2).

mod compare;
mod workspace;

use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::time::{Instant, SystemTime};

use garita_core::ObjectId;
use garita_core::config::{Check, Config};
use garita_core::regenerate::{MAX_FILE_BYTES, Rule, Spec};
use garita_core::report::{Finding, RunError, Severity, Trigger};

use super::builtin::{self, Context, Found, Stop, Timing};
use super::exec::read_tail;
use super::judge::CheckResult;
use crate::git::{self, EntryKind, TreeEntry};
use crate::process::{self, Invocation, Outcome};
use crate::receipts;
use workspace::{Workspace, write_file, write_link};
pub(super) use workspace::{bytes_of, refused_path, shown, under};

/// One `regenerated` check to run.
pub struct Job<'a> {
    pub root: &'a Path,
    pub run_id: &'a str,
    pub config: &'a Config,
    pub check: &'a Check,
    pub spec: &'a Spec,
    /// The tree being judged: the index's at `commit`, else HEAD's.
    pub tree: &'a ObjectId,
    pub trigger: Trigger,
    /// The class requires and enforces the check.
    pub required: bool,
}

/// A committed blob under `paths`, as stored.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Blob {
    kind: EntryKind,
    bytes: Vec<u8>,
}

/// A committed blob outside `paths`, by length and SHA-256, so the `outside-paths` pass
/// need not read it from git again.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Sum {
    len: u64,
    sha256: [u8; 32],
}

impl Sum {
    fn of(bytes: &[u8]) -> Self {
        use sha2::Digest;
        Self {
            len: bytes.len() as u64,
            sha256: sha2::Sha256::digest(bytes).into(),
        }
    }
}

/// What the tree holds as extracted: blobs under `paths` whole, every other blob by its sum.
struct Extracted {
    committed: BTreeMap<Vec<u8>, Blob>,
    sums: BTreeMap<Vec<u8>, Sum>,
}

/// Why the check stopped: a [`Stop`], or a file over [`MAX_FILE_BYTES`] with its finding.
enum Halt {
    Stop(Stop),
    TooLarge(Box<Finding>, Stop),
}

impl From<Stop> for Halt {
    fn from(stop: Stop) -> Self {
        Halt::Stop(stop)
    }
}

impl From<RunError> for Halt {
    fn from(e: RunError) -> Self {
        Halt::Stop(Stop::from(e))
    }
}

fn too_large(job: &Job<'_>, path: &[u8], size: u64) -> Halt {
    let message = format!(
        "is {size} bytes, over the {MAX_FILE_BYTES} bytes a `regenerated` check reads, so it was not compared"
    );
    let mut finding = rule_finding(job, Rule::TooLarge, Some(shown(path)), message);
    finding.repro_argv = Some(garita_core::report::rerun_argv(
        Some(job.trigger),
        &[&job.check.name],
        &[],
    ));
    let stop = Stop::environment(format!(
        "`{}` is {size} bytes, over the {MAX_FILE_BYTES}-byte limit of a `regenerated` check",
        shown(path)
    ));
    Halt::TooLarge(Box::new(finding), stop)
}

impl Job<'_> {
    fn context(&self) -> Context<'_> {
        Context {
            config: self.config,
            check: self.check,
            trigger: self.trigger,
            required: self.required,
        }
    }
}

pub fn run(job: &Job<'_>) -> CheckResult {
    let started = SystemTime::now();
    let clock = Instant::now();
    let cx = job.context();
    let deadline = builtin::deadline(clock, job.config.timeout(job.check, job.trigger));
    let output = receipts::output_path(job.root, job.run_id, &job.check.name).ok();
    let mut found = Found::default();
    let mut tail = String::new();
    let outcome = Workspace::create(job.root)
        .map_err(Stop::from)
        .and_then(|ws| {
            let log = output
                .clone()
                .unwrap_or_else(|| ws.base().join("output.log"));
            let done = match regenerate(job, &ws, deadline, &log, &mut found) {
                Ok(()) => Ok(()),
                Err(Halt::Stop(stop)) => Err(stop),
                Err(Halt::TooLarge(finding, stop)) => {
                    found.findings.push(*finding);
                    Err(stop)
                }
            };
            tail = read_tail(&log);
            done
        });
    let not_run = match outcome {
        Ok(()) => None,
        Err(Stop::NotRun(e)) => Some(e),
        Err(Stop::TimedOut) => {
            found
                .findings
                .push(builtin::crash(&cx, &builtin::timed_out(&cx)));
            None
        }
    };
    if found.examined == Some(0) {
        found.no_op = Some(format!(
            "{} compared nothing: no file matches `paths` in the tree or in what the generator wrote",
            job.check.name
        ));
    }
    let timing = Timing {
        started,
        duration: clock.elapsed(),
        output,
        tail,
    };
    builtin::result(&cx, found, not_run, timing)
}

fn regenerate(
    job: &Job<'_>,
    ws: &Workspace,
    deadline: Instant,
    log: &Path,
    found: &mut Found,
) -> Result<(), Halt> {
    let entries =
        git::ls_tree(job.root, job.tree, deadline).map_err(|e| Stop::git(e, "read the tree"))?;
    if let Some(why) = entries.iter().find_map(|e| refused_path(&e.path)) {
        return Err(Stop::environment(why).into());
    }
    let extracted = extract(job, ws, &entries, deadline)?;
    kept_as_named(ws, &entries)?;
    for e in entries.iter().filter(|e| e.kind == EntryKind::Gitlink) {
        let message = "a submodule is not written into the extracted tree, so the generator does not see its files".to_string();
        found
            .findings
            .push(file_finding(job, Rule::SubmoduleSkipped, &e.path, message));
    }
    for path in extracted.committed.keys() {
        let at = under(&ws.tree(), path)?;
        std::fs::remove_file(&at)
            .map_err(|e| Stop::environment(format!("could not delete `{}`: {e}", shown(path))))?;
    }
    let remaining = deadline.saturating_duration_since(Instant::now());
    let mut invocation = Invocation::new(job.spec.generate.clone(), &ws.tree(), remaining, log);
    invocation.env = environment(job.spec, ws);
    invocation.clear_env = true;
    let finished = match process::run(&invocation) {
        Err(e) => return Err(Stop::environment(format!("the generator: {e}")).into()),
        Ok(Outcome::CouldNotStart { reason }) => return Err(Stop::environment(reason).into()),
        Ok(Outcome::Ran(finished)) => finished,
    };
    found.exit_code = finished.exit_code;
    if finished.timed_out {
        return Err(Stop::TimedOut.into());
    }
    if let Some(signal) = finished.signal {
        found.findings.push(builtin::crash(
            &job.context(),
            &format!("was killed by signal {signal}"),
        ));
        return Ok(());
    }
    if let Some(code) = finished.exit_code.filter(|c| *c != 0) {
        let message = format!(
            "the generator `{}` exited with code {code}; its output is in the check's output",
            job.spec.generate.first().map_or("", String::as_str)
        );
        found
            .findings
            .push(rule_finding(job, Rule::GeneratorFailed, None, message));
        return Ok(());
    }
    let compared = compare::compare(job, ws, &entries, &extracted, deadline, log)?;
    found.examined = Some(compared.examined);
    found.findings.extend(compared.findings);
    Ok(())
}

/// Writes every blob of the tree under the workspace, as stored, with symlinks last so no
/// write passes through one.
fn extract(
    job: &Job<'_>,
    ws: &Workspace,
    entries: &[TreeEntry],
    deadline: Instant,
) -> Result<Extracted, Halt> {
    let dir = ws.tree();
    let blobs: Vec<&TreeEntry> = entries
        .iter()
        .filter(|e| e.kind != EntryKind::Gitlink)
        .collect();
    let oids: Vec<&str> = blobs.iter().map(|e| e.oid.as_str()).collect();
    let mut committed = BTreeMap::new();
    let mut sums = BTreeMap::new();
    let mut links: Vec<(&[u8], PathBuf, Vec<u8>)> = Vec::new();
    let mut sink = |i: usize, body: &[u8]| -> Result<(), String> {
        let Some(e) = blobs.get(i) else {
            return Err("git returned more blobs than asked for".to_string());
        };
        let path = under(&dir, &e.path).map_err(|e| e.message)?;
        if generated(job.spec, &e.path) {
            committed.insert(
                e.path.clone(),
                Blob {
                    kind: e.kind,
                    bytes: body.to_vec(),
                },
            );
        } else {
            sums.insert(e.path.clone(), Sum::of(body));
        }
        let written = match e.kind {
            EntryKind::File { executable } => write_file(&path, body, executable),
            EntryKind::Symlink => {
                links.push((&e.path, path, body.to_vec()));
                Ok(())
            }
            EntryKind::Gitlink => Ok(()),
        };
        written.map_err(|err| refused(&e.path, &err.to_string()))
    };
    match git::cat_blobs(job.root, &oids, MAX_FILE_BYTES, deadline, &mut sink) {
        Err(git::GitError::TooLarge { index, size }) => {
            let path = blobs.get(index).map_or(&[][..], |e| e.path.as_slice());
            return Err(too_large(job, path, size));
        }
        read => read.map_err(|e| Stop::git(e, "extract the tree"))?,
    }
    for (rel, path, target) in links {
        write_link(&path, &target).map_err(|e| Stop::environment(refused(rel, &e.to_string())))?;
    }
    Ok(Extracted { committed, sums })
}

fn refused(path: &[u8], why: &str) -> String {
    format!(
        "the filesystem would not hold `{}` as the tree names it, so the tree cannot be extracted faithfully: {why}",
        shown(path)
    )
}

/// Fails unless every blob of the tree is on disk under exactly its own name, so a
/// filesystem that folds case or Unicode normalization cannot merge two paths unnoticed.
fn kept_as_named(ws: &Workspace, entries: &[TreeEntry]) -> Result<(), Stop> {
    let expected: BTreeSet<&[u8]> = entries
        .iter()
        .filter(|e| e.kind != EntryKind::Gitlink)
        .map(|e| e.path.as_slice())
        .collect();
    let written = workspace::walk(&ws.tree())?;
    match unkept(&expected, &written) {
        Some(path) => Err(Stop::environment(refused(
            path,
            "another path of the tree landed on the same name, or the name was changed",
        ))),
        None => Ok(()),
    }
}

/// The first path that is in the tree and not on disk, else on disk and not in the tree.
fn unkept<'a, V>(
    expected: &BTreeSet<&'a [u8]>,
    written: &'a BTreeMap<Vec<u8>, V>,
) -> Option<&'a [u8]> {
    expected
        .iter()
        .copied()
        .find(|p| !written.contains_key(*p))
        .or_else(|| {
            written
                .keys()
                .map(Vec::as_slice)
                .find(|p| !expected.contains(p))
        })
}

fn generated(spec: &Spec, path: &[u8]) -> bool {
    spec.generated(&shown(path))
}

/// The generator's environment: the allowlist of RFC-8 §3 and nothing else.
fn environment(spec: &Spec, ws: &Workspace) -> Vec<(OsString, OsString)> {
    let mut env: Vec<(OsString, OsString)> = std::env::vars_os()
        .filter(|(k, _)| k.to_str().is_some_and(|k| spec.passes(k)))
        .collect();
    let rustup = std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".rustup"));
    if !env.iter().any(|(k, _)| k == "RUSTUP_HOME") {
        if let Some(rustup) = rustup.filter(|r| r.is_dir()) {
            env.push(("RUSTUP_HOME".into(), rustup.into_os_string()));
        }
    }
    env.push(("HOME".into(), ws.home().into_os_string()));
    env.push((
        "GIT_CEILING_DIRECTORIES".into(),
        ws.base().as_os_str().to_os_string(),
    ));
    env
}

fn rule_finding(job: &Job<'_>, rule: Rule, file: Option<String>, message: String) -> Finding {
    let severity = match rule {
        Rule::SubmoduleSkipped | Rule::OutsidePaths => Severity::Info,
        _ => Severity::Error,
    };
    let rule = rule.rule_id();
    Finding {
        check: Some(job.check.name.clone()),
        severity,
        fingerprint: Some(garita_core::adapter::fingerprint(
            &rule,
            file.as_deref(),
            "",
        )),
        rule,
        file,
        line: None,
        column: None,
        message,
        fix: None,
        fix_argv: None,
        repro_argv: None,
        needs: None,
    }
}

/// A finding about one file, which names the generator as its fix and the run that repeats it.
fn file_finding(job: &Job<'_>, rule: Rule, path: &[u8], message: String) -> Finding {
    let mut f = rule_finding(job, rule, Some(shown(path)), message);
    if rule != Rule::SubmoduleSkipped {
        f.fix = Some(garita_core::argv::join(&job.spec.generate));
        f.fix_argv = Some(job.spec.generate.clone());
        f.repro_argv = Some(garita_core::report::rerun_argv(
            Some(job.trigger),
            &[&job.check.name],
            &[],
        ));
    }
    f
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tree_path_folded_onto_another_is_named() {
        let expected: BTreeSet<&[u8]> = [&b"D/x.txt"[..], b"d/y.txt"].into_iter().collect();
        let folded: BTreeMap<Vec<u8>, ()> =
            [(b"D/x.txt".to_vec(), ()), (b"D/y.txt".to_vec(), ())].into();
        assert_eq!(unkept(&expected, &folded), Some(&b"d/y.txt"[..]));
        let kept: BTreeMap<Vec<u8>, ()> =
            [(b"D/x.txt".to_vec(), ()), (b"d/y.txt".to_vec(), ())].into();
        assert_eq!(unkept(&expected, &kept), None);
        let renamed: BTreeMap<Vec<u8>, ()> = [
            (b"D/x.txt".to_vec(), ()),
            (b"d/y.txt".to_vec(), ()),
            (b"e\xcc\x81".to_vec(), ()),
        ]
        .into();
        assert_eq!(unkept(&expected, &renamed), Some(&b"e\xcc\x81"[..]));
    }
}
