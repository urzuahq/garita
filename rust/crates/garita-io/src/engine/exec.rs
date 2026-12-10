use std::fs::{self, File};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread;
use std::time::{Duration, Instant, SystemTime};

use garita_core::argv::quote;
use garita_core::report::RunError;

use super::plan::{Plan, Unit};
use super::turbo::{self, TaskLog};
use crate::process::{self, Invocation, Outcome};
use crate::receipts;
use crate::shown::shown;

/// Where output goes when not even a scratch file can hold it; the verdict does not depend on it.
pub(super) const NULL_DEVICE: &str = if cfg!(windows) { "NUL" } else { "/dev/null" };
const TAIL_BYTES: u64 = 64 * 1024;
const REPORT_CAP: u64 = 64 * 1024 * 1024;

#[derive(Debug, Clone)]
pub struct UnitRun {
    pub unit: Unit,
    /// `Err` when garita itself failed around the tool.
    pub outcome: Result<Outcome, RunError>,
    pub turbo: Option<Result<Vec<TaskLog>, String>>,
    /// The report the tool wrote to the file garita named, or why it could not be read.
    pub report: Option<Result<String, String>>,
}

#[derive(Debug, Clone)]
pub struct Executed {
    pub runs: Vec<UnitRun>,
    pub started: SystemTime,
    pub finished: SystemTime,
    pub duration: Duration,
    /// The check's full output, and its tail.
    pub output: Option<PathBuf>,
    pub tail: String,
}

/// Runs every plan on a pool sized to the machine; each plan's units run in turn, and `via`
/// plans run one after another, since each reads the run summary its task runner leaves.
pub fn run_all(root: &Path, run_id: &str, plans: &[Plan<'_>]) -> Vec<Executed> {
    let jobs = jobs(plans);
    let workers = thread::available_parallelism()
        .map_or(1, std::num::NonZeroUsize::get)
        .min(jobs.len())
        .max(1);
    let next = AtomicUsize::new(0);
    let slots: Mutex<Vec<Option<Executed>>> = Mutex::new(vec![None; plans.len()]);
    thread::scope(|s| {
        for _ in 0..workers {
            s.spawn(|| {
                loop {
                    let j = next.fetch_add(1, Ordering::Relaxed);
                    let Some(job) = jobs.get(j) else { break };
                    for &i in job {
                        let Some(plan) = plans.get(i) else { continue };
                        let done = execute(root, run_id, plan);
                        let mut slots = slots
                            .lock()
                            .unwrap_or_else(std::sync::PoisonError::into_inner);
                        if let Some(slot) = slots.get_mut(i) {
                            *slot = Some(done);
                        }
                    }
                }
            });
        }
    });
    slots
        .into_inner()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .into_iter()
        .map(|slot| slot.unwrap_or_else(lost))
        .collect()
}

/// Plan indices grouped into jobs: every `via` plan in one job, in config order, and each other
/// plan alone.
fn jobs(plans: &[Plan<'_>]) -> Vec<Vec<usize>> {
    let (via, alone): (Vec<usize>, Vec<usize>) =
        (0..plans.len()).partition(|&i| plans.get(i).is_some_and(|p| p.turbo));
    std::iter::once(via)
        .filter(|job| !job.is_empty())
        .chain(alone.into_iter().map(|i| vec![i]))
        .collect()
}

fn lost() -> Executed {
    let now = SystemTime::now();
    Executed {
        runs: vec![UnitRun {
            unit: Unit {
                argv: Vec::new(),
                cwd: String::new(),
                files: 0,
                actors: false,
            },
            outcome: Err(RunError::internal(
                "the worker running this check stopped without a result",
            )),
            turbo: None,
            report: None,
        }],
        started: now,
        finished: now,
        duration: Duration::ZERO,
        output: None,
        tail: String::new(),
    }
}

fn execute(root: &Path, run_id: &str, plan: &Plan<'_>) -> Executed {
    let started = SystemTime::now();
    let clock = Instant::now();
    let name = &plan.check.name;
    let main = receipts::output_path(root, run_id, name).ok();
    let scratch = main.is_none().then(|| Scratch::new(run_id, name));
    let reports = (!plan.turbo && plan.parser.reads_report_file())
        .then(|| Scratch::new(run_id, &format!("{name}-reports")));
    let mut runs = Vec::new();
    let mut parts = Vec::new();
    for (i, unit) in plan.units.iter().enumerate() {
        let path = match (&main, plan.units.len()) {
            (Some(main), 1) => Some(main.clone()),
            (Some(_), _) => receipts::output_path(root, run_id, &format!("{name}.part{i}")).ok(),
            (None, _) => scratch.as_ref().and_then(|s| s.file(i)),
        };
        let report = reports.as_ref().map(|r| r.named(&format!("{i}.json")));
        let run = run_unit(root, plan, unit, path.as_deref(), report);
        if let Some(path) = path {
            parts.push((unit, path));
        }
        let stop = !matches!(run.outcome, Ok(Outcome::Ran(_)));
        runs.push(run);
        if stop {
            break;
        }
    }
    let duration = clock.elapsed();
    let output = main;
    let tail = match parts.len() {
        0 => String::new(),
        1 => parts
            .first()
            .map(|(_, path)| read_tail(path))
            .unwrap_or_default(),
        n => {
            let failed = runs.iter().position(|r| !succeeded(&r.outcome));
            parts
                .get(failed.unwrap_or(n - 1).min(n - 1))
                .map(|(_, path)| read_tail(path))
                .unwrap_or_default()
        }
    };
    drop(scratch);
    drop(reports);
    if let (Some(main), true) = (&output, parts.len() > 1) {
        if let Err(e) = join_parts(main, &parts) {
            let reason = format!("could not join the output of {name}: {e}");
            runs.push(UnitRun {
                unit: Unit {
                    argv: Vec::new(),
                    cwd: String::new(),
                    files: 0,
                    actors: false,
                },
                outcome: Err(RunError::environment(reason)),
                turbo: None,
                report: None,
            });
        }
    }
    Executed {
        runs,
        started,
        finished: SystemTime::now(),
        duration,
        output,
        tail,
    }
}

fn succeeded(outcome: &Result<Outcome, RunError>) -> bool {
    matches!(outcome, Ok(Outcome::Ran(f)) if f.exit_code == Some(0))
}

/// A private directory in the system temp dir, removed when dropped, that holds a check's output
/// when the receipt store cannot, so its tail can still be read.
struct Scratch(Option<PathBuf>);

impl Scratch {
    fn new(run_id: &str, name: &str) -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "garita-{}-{run_id}-{}-{name}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let mut builder = fs::DirBuilder::new();
        #[cfg(unix)]
        std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
        Self(builder.create(&dir).ok().map(|()| dir))
    }

    fn file(&self, unit: usize) -> Option<PathBuf> {
        self.named(&format!("{unit}.log"))
    }

    fn named(&self, name: &str) -> Option<PathBuf> {
        self.0.as_ref().map(|dir| dir.join(name))
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        if let Some(dir) = &self.0 {
            let _ = fs::remove_dir_all(dir);
        }
    }
}

/// `report` is `Some` for a parser that reads its report from a file: the private file garita
/// offers the tool, or `None` when it could not make one.
fn run_unit(
    root: &Path,
    plan: &Plan<'_>,
    unit: &Unit,
    output: Option<&Path>,
    report: Option<Option<PathBuf>>,
) -> UnitRun {
    let cwd = root.join(&unit.cwd);
    let mut argv = unit.argv.clone();
    let report = match report {
        None => None,
        Some(None) => {
            return UnitRun {
                unit: unit.clone(),
                outcome: Err(RunError::environment(
                    "could not make a private directory for the tool's report",
                )),
                turbo: None,
                report: None,
            };
        }
        Some(Some(own)) => plan
            .parser
            .report_path(&mut argv, &own.to_string_lossy())
            .map(|named| cwd.join(named)),
    };
    let before = plan.turbo.then(|| turbo::snapshot(&cwd));
    let report = report.map(|path| {
        let stamp = fs::symlink_metadata(&path).ok().map(|m| Stamp::of(&m));
        (path, stamp)
    });
    let mut invocation = Invocation::new(
        argv,
        &cwd,
        plan.timeout,
        output.unwrap_or(Path::new(NULL_DEVICE)),
    );
    invocation.env.clone_from(&plan.env);
    invocation.root = Some(root.to_path_buf());
    let outcome = process::run(&invocation).map_err(|e| RunError::environment(e.to_string()));
    let turbo = match (&outcome, before) {
        (Ok(Outcome::Ran(_)), Some(before)) => {
            Some(turbo::read(root, &cwd, &unit.cwd, &before, &unit.argv))
        }
        _ => None,
    };
    // Read before the next unit runs, since units may name the same file.
    let report = match (&outcome, report) {
        (Ok(Outcome::Ran(_)), Some((path, stamp))) => {
            Some(read_report(root, &path, stamp.as_ref()))
        }
        _ => None,
    };
    UnitRun {
        unit: unit.clone(),
        outcome,
        turbo,
        report,
    }
}

/// What tells one file at a path from another, or from itself before a write.
#[derive(Debug, PartialEq, Eq)]
struct Stamp {
    id: (u64, u64),
    changed: (i64, i64),
    modified: Option<SystemTime>,
    len: u64,
}

impl Stamp {
    #[cfg(unix)]
    fn of(m: &fs::Metadata) -> Self {
        use std::os::unix::fs::MetadataExt;
        Self {
            id: (m.dev(), m.ino()),
            changed: (m.ctime(), m.ctime_nsec()),
            modified: m.modified().ok(),
            len: m.len(),
        }
    }

    #[cfg(not(unix))]
    fn of(m: &fs::Metadata) -> Self {
        Self {
            id: (0, 0),
            changed: (0, 0),
            modified: m.modified().ok(),
            len: m.len(),
        }
    }
}

/// The report a tool wrote during this unit: a regular file, not reached through a symlink,
/// created or changed since `before` was taken, and at most [`REPORT_CAP`] bytes.
fn read_report(root: &Path, path: &Path, before: Option<&Stamp>) -> Result<String, String> {
    let place = shown(root, path);
    let mut file = open_no_follow(path).map_err(|e| {
        if e.kind() == io::ErrorKind::NotFound {
            format!("it wrote no JSON report to {place}")
        } else if fs::symlink_metadata(path).is_ok_and(|m| m.file_type().is_symlink()) {
            format!("its JSON report {place} is a symbolic link, which garita does not follow")
        } else {
            format!("its JSON report {place} could not be opened: {e}")
        }
    })?;
    let unreadable = |e: io::Error| format!("its JSON report {place} could not be read: {e}");
    let metadata = file.metadata().map_err(unreadable)?;
    if !metadata.is_file() {
        return Err(format!("its JSON report {place} is not a regular file"));
    }
    if before == Some(&Stamp::of(&metadata)) {
        return Err(format!(
            "it wrote no JSON report to {place}: the file there is unchanged since before this run"
        ));
    }
    let mut bytes = Vec::new();
    (&mut file)
        .take(REPORT_CAP + 1)
        .read_to_end(&mut bytes)
        .map_err(unreadable)?;
    if u64::try_from(bytes.len()).unwrap_or(u64::MAX) > REPORT_CAP {
        return Err(format!(
            "its JSON report {place} is larger than {} MiB",
            REPORT_CAP >> 20
        ));
    }
    String::from_utf8(bytes).map_err(|_| format!("its JSON report {place} is not UTF-8"))
}

/// Opens without following a final symlink, and without blocking on a FIFO.
#[cfg(unix)]
fn open_no_follow(path: &Path) -> io::Result<File> {
    use std::os::unix::fs::OpenOptionsExt;
    fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)
}

#[cfg(not(unix))]
fn open_no_follow(path: &Path) -> io::Result<File> {
    if fs::symlink_metadata(path)?.file_type().is_symlink() {
        return Err(io::Error::other("a symbolic link"));
    }
    File::open(path)
}

/// One command per unit as a single readable line: `(cd dir && tool args)` outside the root.
pub fn command_line(units: &[Unit]) -> String {
    let one = |u: &Unit| {
        let argv: Vec<String> = u.argv.iter().map(|a| quote(a)).collect();
        if u.cwd.is_empty() {
            argv.join(" ")
        } else {
            format!("(cd {} && {})", quote(&u.cwd), argv.join(" "))
        }
    };
    units.iter().map(one).collect::<Vec<_>>().join("; ")
}

fn join_parts(main: &Path, parts: &[(&Unit, PathBuf)]) -> io::Result<()> {
    let mut out = File::create(main)?;
    for (unit, path) in parts {
        writeln!(out, "==> {} <==", command_line(std::slice::from_ref(*unit)))?;
        io::copy(&mut File::open(path)?, &mut out)?;
        writeln!(out)?;
        fs::remove_file(path)?;
    }
    out.flush()
}

/// The last characters of a file, as the receipt's `output_tail`, with control characters replaced.
pub fn read_tail(path: &Path) -> String {
    let read = || -> io::Result<String> {
        let mut file = File::open(path)?;
        let len = file.metadata()?.len();
        file.seek(SeekFrom::Start(len.saturating_sub(TAIL_BYTES)))?;
        let mut bytes = Vec::new();
        file.read_to_end(&mut bytes)?;
        Ok(String::from_utf8_lossy(&bytes).into_owned())
    };
    read()
        .map(|text| garita_core::adapter::sanitize(garita_core::receipt::output_tail(&text)))
        .unwrap_or_default()
}
