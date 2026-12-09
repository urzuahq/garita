use std::collections::{BTreeMap, BTreeSet};

use serde::Deserialize;

use super::{Outcome, ParseContext, Parsed, ToolFinding, ToolOutput, clip, nonzero, rebase};
use crate::report::{Examined, Severity};

pub const TESTS: &str = "tests";
pub const PACKAGES: &str = "packages";

const TEST_FAILED: &str = "cargo/test-failed";
const DETAIL_LINES: usize = 12;

#[derive(Deserialize)]
struct Message {
    reason: String,
    #[serde(default)]
    package_id: Option<String>,
    #[serde(default)]
    manifest_path: Option<String>,
    #[serde(default)]
    message: Option<Diagnostic>,
}

#[derive(Deserialize)]
struct Diagnostic {
    message: String,
    level: String,
    #[serde(default)]
    code: Option<Code>,
    #[serde(default)]
    spans: Vec<Span>,
}

#[derive(Deserialize)]
struct Code {
    code: String,
}

#[derive(Deserialize)]
struct Span {
    file_name: String,
    line_start: u64,
    column_start: u64,
    is_primary: bool,
}

/// Parses `cargo build`, `check`, `clippy` and `test` run with `--message-format=json`: the
/// compiler's diagnostics from cargo's JSON lines, and failed tests from libtest's text, which
/// shares stdout with them.
pub fn parse(output: &ToolOutput<'_>, context: &ParseContext<'_>) -> Parsed {
    let Some(exit) = output.exit_code else {
        return Parsed::killed();
    };
    let mut read = Read::default();
    for line in output.stdout.lines() {
        read.line(line, context);
    }
    read.close_section();
    let mut findings = read.diagnostics;
    findings.extend(read.failed.iter().map(|name| {
        let detail = read.details.get(name).filter(|d| !d.is_empty());
        test_failed(match detail {
            Some(detail) => format!("test `{name}` failed: {detail}"),
            None => format!("test `{name}` failed"),
        })
    }));
    findings.extend(read.unnamed);
    let mut examined = Examined::new();
    if read.messages > 0 {
        let packages = u64::try_from(read.packages.len()).unwrap_or(u64::MAX);
        examined.insert(PACKAGES.to_string(), packages);
    }
    if let Some(tests) = read.tests {
        examined.insert(TESTS.to_string(), tests);
    }
    if findings.is_empty() && exit != 0 {
        let mut parsed = Parsed::unrecognized("cargo", exit, output);
        parsed.examined = examined;
        return parsed;
    }
    if findings.is_empty() && read.messages == 0 && read.tests.is_none() {
        return Parsed::crashed(
            "cargo printed no JSON messages and no test results; the command needs `--message-format=json`",
        );
    }
    let nothing = read.tests == Some(0) || (read.tests.is_none() && read.packages.is_empty());
    let outcome = if !findings.is_empty() {
        Outcome::Findings
    } else if nothing {
        Outcome::Nothing
    } else {
        Outcome::Clean
    };
    Parsed {
        outcome,
        findings,
        examined,
        notable: Vec::new(),
    }
}

fn test_failed(message: String) -> ToolFinding {
    ToolFinding {
        severity: Severity::Error,
        rule: TEST_FAILED.to_string(),
        file: None,
        line: None,
        column: None,
        message,
        fix: None,
    }
}

type Key = (
    Severity,
    String,
    Option<String>,
    Option<u64>,
    Option<u64>,
    String,
);

#[derive(Default)]
struct Read {
    diagnostics: Vec<ToolFinding>,
    /// Everything a finding shows, since `--all-targets` reports a lint once per target.
    seen: BTreeSet<Key>,
    packages: BTreeSet<String>,
    messages: usize,
    tests: Option<u64>,
    failed: Vec<String>,
    /// The failed tests named so far in the current test binary, which a `test result:` line
    /// closes.
    named: BTreeSet<String>,
    unnamed: Vec<ToolFinding>,
    details: BTreeMap<String, String>,
    section: Option<(String, Vec<String>)>,
    /// Inside a `failures:` block, whose indented lines name failed tests.
    listing: bool,
}

impl Read {
    fn line(&mut self, line: &str, context: &ParseContext<'_>) {
        let line = line.trim_end_matches('\r');
        if line.starts_with('{') {
            if let Ok(message) = serde_json::from_str::<Message>(line) {
                self.message(message, context);
                return;
            }
        }
        // A test's own output can add findings but must never hide a real failure.
        if let Some(name) = line
            .strip_prefix("test ")
            .and_then(|l| l.strip_suffix(" ... FAILED"))
        {
            self.name(name);
            return;
        }
        if let Some(name) = line
            .strip_prefix("---- ")
            .and_then(|l| l.strip_suffix(" stdout ----"))
        {
            self.close_section();
            self.listing = false;
            self.name(name);
            self.section = Some((name.to_string(), Vec::new()));
            return;
        }
        let closing = self.section.is_none() || self.listing;
        if line == "failures:" {
            self.listing = true;
        } else if self.listing {
            match line.strip_prefix("    ") {
                Some(name) if !name.trim().is_empty() => self.name(name.trim_end()),
                _ if line.trim().is_empty() => {}
                _ => self.listing = false,
            }
        }
        if let Some((ran, failed)) = result_count(line).filter(|_| closing) {
            self.close_section();
            self.listing = false;
            self.tests = Some(self.tests.unwrap_or(0).saturating_add(ran));
            let named = u64::try_from(self.named.len()).unwrap_or(u64::MAX);
            if failed > named {
                let more = failed - named;
                self.unnamed.push(test_failed(format!(
                    "{more} more failed test(s) in a test binary were not named in cargo's output"
                )));
            }
            self.named.clear();
        } else if let Some((_, lines)) = &mut self.section {
            lines.push(line.to_string());
        }
    }

    fn name(&mut self, name: &str) {
        if self.named.insert(name.to_string()) {
            self.failed.push(name.to_string());
        }
    }

    fn message(&mut self, message: Message, context: &ParseContext<'_>) {
        self.messages += 1;
        if let Some(id) = message
            .package_id
            .filter(|id| id.starts_with("path+file://") || id.contains("(path+file://"))
        {
            self.packages.insert(id);
        }
        if message.reason != "compiler-message" {
            return;
        }
        let Some(diagnostic) = message.message else {
            return;
        };
        let Some(severity) = severity(&diagnostic.level) else {
            return;
        };
        let span = diagnostic
            .spans
            .iter()
            .find(|s| s.is_primary)
            .or(diagnostic.spans.first());
        let file = span.map(|s| locate(&s.file_name, message.manifest_path.as_deref(), context));
        let finding = ToolFinding {
            severity,
            rule: rule(diagnostic.code.as_ref().map(|c| c.code.as_str())),
            file,
            line: span.and_then(|s| nonzero(s.line_start)),
            column: span.and_then(|s| nonzero(s.column_start)),
            message: diagnostic.message,
            fix: None,
        };
        let key = (
            finding.severity,
            finding.rule.clone(),
            finding.file.clone(),
            finding.line.map(|n| n.get()),
            finding.column.map(|n| n.get()),
            finding.message.clone(),
        );
        if self.seen.insert(key) {
            self.diagnostics.push(finding);
        }
    }

    fn close_section(&mut self) {
        if let Some((name, lines)) = self.section.take() {
            self.details.insert(name, panic_detail(&lines));
        }
    }
}

/// The panic message in a failed test's captured output, without the thread and location line.
fn panic_detail(lines: &[String]) -> String {
    let Some(at) = lines.iter().position(|l| l.contains(" panicked at ")) else {
        return String::new();
    };
    let head = lines[at].as_str();
    let mut detail: Vec<&str> = Vec::new();
    if !head.ends_with(':') {
        if let Some((_, rest)) = head.split_once(" panicked at ") {
            detail.push(rest);
        }
    }
    detail.extend(
        lines[at + 1..]
            .iter()
            .map(String::as_str)
            .take_while(|l| !l.is_empty() && !l.starts_with("note: run with `RUST_BACKTRACE"))
            .take(DETAIL_LINES),
    );
    clip(detail.join("\n").trim()).to_string()
}

/// `test result: ok. 3 passed; 1 failed; ...` gives the tests that ran, passed and failed, and
/// how many failed.
fn result_count(line: &str) -> Option<(u64, u64)> {
    let rest = line.strip_prefix("test result: ")?;
    let (_, counts) = rest.split_once(". ")?;
    let (mut ran, mut failures) = (0u64, 0u64);
    for part in counts.split(';') {
        let mut words = part.split_whitespace();
        let n = words.next().and_then(|w| w.parse::<u64>().ok());
        match (n, words.next()) {
            (Some(n), Some("passed")) => ran = ran.saturating_add(n),
            (Some(n), Some("failed")) => {
                ran = ran.saturating_add(n);
                failures = n;
            }
            _ => {}
        }
    }
    Some((ran, failures))
}

/// `clippy::needless_return` stays as it is; a compiler code becomes `rustc/E0308`.
fn rule(code: Option<&str>) -> String {
    match code.map(str::trim).filter(|c| !c.is_empty()) {
        Some(code) if code.contains("::") => code.to_string(),
        Some(code) => format!("rustc/{code}"),
        None => "rustc/unknown".to_string(),
    }
}

/// `None` for a `failure-note`, which only points at `rustc --explain`. An unknown level
/// counts as an error, so a new one cannot pass the gate unseen.
fn severity(level: &str) -> Option<Severity> {
    match level {
        "failure-note" => None,
        "warning" => Some(Severity::Warning),
        "note" | "help" => Some(Severity::Info),
        _ => Some(Severity::Error),
    }
}

/// A span's file as a repository-relative path. rustc runs from the workspace root for a
/// workspace member and from the package root otherwise, and names files relative to where it
/// ran, so that directory is recovered from the package's manifest path.
fn locate(file: &str, manifest: Option<&str>, context: &ParseContext<'_>) -> String {
    let file = file.replace('\\', "/");
    let absolute = match manifest {
        _ if is_absolute(&file) => Some(file.clone()),
        Some(manifest) => {
            let manifest = manifest.replace('\\', "/");
            manifest
                .rsplit_once('/')
                .map(|(dir, _)| format!("{}/{file}", rustc_dir(dir, &file)))
        }
        None => None,
    };
    match absolute {
        Some(path) if !context.root.is_empty() => {
            let path = rebase("", &path);
            let root = context.root.replace('\\', "/");
            let root = root.trim_end_matches('/');
            match path.strip_prefix(root).and_then(|r| r.strip_prefix('/')) {
                Some(inside) => rebase("", inside),
                None => path,
            }
        }
        _ => rebase(context.cwd, &file),
    }
}

/// The farthest ancestor of `package` whose path down to `package` begins `file`, else
/// `package` itself. A package-root crate whose file path starts with its own directory's name
/// is ambiguous, and the ancestor wins.
fn rustc_dir<'a>(package: &'a str, file: &str) -> &'a str {
    let mut at = 0;
    while let Some(slash) = package.get(at..).and_then(|rest| rest.find('/')) {
        let split = at + slash;
        let below = package.get(split + 1..).unwrap_or_default();
        if !below.is_empty()
            && file
                .strip_prefix(below)
                .is_some_and(|rest| rest.starts_with('/'))
        {
            return package.get(..split).unwrap_or_default();
        }
        at = split + 1;
    }
    package
}

fn is_absolute(path: &str) -> bool {
    let bytes = path.as_bytes();
    path.starts_with('/') || matches!(bytes, [drive, b':', b'/', ..] if drive.is_ascii_alphabetic())
}
