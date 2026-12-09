use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

use garita_core::adapter::turbo::{self, CacheStatus};
use garita_core::adapter::{
    Adapter, FILES, Outcome, ParseContext, Parsed, ToolOutput, count_project_files,
};

const OXLINT: &str = "oxlint@1.94.0";
const OXFMT: &str = "oxfmt@0.79.0";
const TSC: &str = "tsc@5.8.3";
const TSGO: &str = "tsgo@7.0.0-dev.20260707.2";
const TURBO: &str = "turbo@2.5.6";
const CARGO: &str = "cargo@1.100.0";
const VITEST4: &str = "vitest@4.1.12";
const VITEST5: &str = "vitest@5.1.2";
/// What the cargo recordings put in place of the scratch workspace's absolute path.
const WORKSPACE: &str = "<WORKSPACE>";

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/recordings")
}

fn read(path: &Path) -> String {
    fs::read_to_string(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

struct Recording {
    cwd: String,
    stdout: String,
    stderr: String,
    exit_code: Option<i32>,
}

fn recording(tool: &str, case: &str) -> Recording {
    let dir = root().join(tool).join(case);
    let cmd = read(&dir.join("cmd"));
    let cwd = cmd.lines().next().unwrap_or(".").trim();
    Recording {
        cwd: if cwd == "." {
            String::new()
        } else {
            cwd.to_string()
        },
        stdout: read(&dir.join("stdout")),
        stderr: read(&dir.join("stderr")),
        exit_code: read(&dir.join("exit_code")).trim().parse().ok(),
    }
}

fn cases(tool: &str) -> BTreeSet<String> {
    let entries = fs::read_dir(root().join(tool)).unwrap();
    entries
        .map(|e| e.unwrap())
        .filter(|e| e.file_type().unwrap().is_dir())
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect()
}

fn tools() -> BTreeSet<String> {
    fs::read_dir(root())
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect()
}

#[test]
fn every_recorded_tool_version_is_tested() {
    let known: BTreeSet<String> = [OXLINT, OXFMT, TSC, TSGO, TURBO, CARGO, VITEST4, VITEST5]
        .map(String::from)
        .into();
    assert_eq!(tools(), known, "a recorded tool version has no test table");
}

/// One recording's expected parse: outcome, finding count, `examined.files`, and the first
/// finding's file, line, rule and a piece of its message.
struct Expect {
    case: &'static str,
    outcome: &'static str,
    findings: usize,
    files: Option<u64>,
    first: Option<(
        Option<&'static str>,
        Option<u64>,
        &'static str,
        &'static str,
    )>,
}

const fn e(
    case: &'static str,
    outcome: &'static str,
    findings: usize,
    files: Option<u64>,
) -> Expect {
    Expect {
        case,
        outcome,
        findings,
        files,
        first: None,
    }
}

const UNFORMATTED: &str = "File is not formatted";

/// A non-zero exit whose output the parser does not recognise: one blocking finding.
fn unrecognized(case: &'static str, tool: &'static str, exit: i32) -> Expect {
    let rule = match tool {
        "oxlint" => "oxlint/unrecognized-output",
        "cargo" => "cargo/unrecognized-output",
        _ => "oxfmt/unrecognized-output",
    };
    let said = match exit {
        1 => "exited with code 1",
        101 => "exited with code 101",
        _ => "exited with code 2",
    };
    e(case, "findings", 1, None).first(None, None, rule, said)
}

impl Expect {
    const fn first(
        mut self,
        file: Option<&'static str>,
        line: Option<u64>,
        rule: &'static str,
        message: &'static str,
    ) -> Self {
        self.first = Some((file, line, rule, message));
        self
    }
}

fn check_table(tool: &str, adapter: Adapter, table: &[Expect]) {
    let expected: BTreeSet<String> = table.iter().map(|x| x.case.to_string()).collect();
    assert_eq!(
        expected.len(),
        table.len(),
        "{tool}: a case is listed twice"
    );
    let recorded = cases(tool);
    let untested: Vec<_> = recorded.difference(&expected).collect();
    let stale: Vec<_> = expected.difference(&recorded).collect();
    assert!(
        untested.is_empty(),
        "{tool}: recordings without expectations: {untested:?}"
    );
    assert!(
        stale.is_empty(),
        "{tool}: expectations without recordings: {stale:?}"
    );
    for x in table {
        let r = recording(tool, x.case);
        let output = ToolOutput {
            stdout: &r.stdout,
            stderr: &r.stderr,
            exit_code: r.exit_code,
        };
        let context = ParseContext {
            cwd: &r.cwd,
            files: None,
            root: WORKSPACE,
        };
        let parsed = adapter.parse(&output, &context);
        assert_case(tool, x, &parsed);
    }
}

fn assert_case(tool: &str, x: &Expect, parsed: &Parsed) {
    let at = format!("{tool}/{}", x.case);
    assert_eq!(
        parsed.outcome.name(),
        x.outcome,
        "{at}: {:?}",
        parsed.outcome
    );
    assert_eq!(parsed.findings.len(), x.findings, "{at}");
    assert_eq!(parsed.examined.get(FILES).copied(), x.files, "{at}");
    if let Some((file, line, rule, message)) = x.first {
        let first = &parsed.findings[0];
        assert_eq!(first.file.as_deref(), file, "{at}");
        assert_eq!(first.line.map(|l| l.get()), line, "{at}");
        assert_eq!(first.rule, rule, "{at}");
        assert!(first.message.contains(message), "{at}: {:?}", first.message);
    }
    for finding in &parsed.findings {
        let fingerprint = finding.fingerprint();
        assert_eq!(fingerprint.len(), 16, "{at}");
        if let Some(file) = &finding.file {
            assert!(
                !file.starts_with("./") && !file.contains('\\'),
                "{at}: {file}"
            );
        }
    }
}

const DEBUGGER: &str = "`debugger` statement is not allowed (help: Remove the debugger statement)";
const LINT_ERROR: Option<&str> = Some("packages/app/src/lint-error.ts");

#[test]
fn oxlint_recordings() {
    let rule = "oxlint/eslint/no-debugger";
    let table = [
        e("clean-default", "clean", 0, Some(3)),
        e("clean-json", "clean", 0, Some(3)),
        e("errors-two-files-default", "findings", 2, Some(5)).first(
            LINT_ERROR,
            Some(2),
            rule,
            DEBUGGER,
        ),
        e("errors-two-files-json", "findings", 2, Some(5)).first(
            Some("packages/app/src/lint-error-2.ts"),
            Some(2),
            rule,
            DEBUGGER,
        ),
        unrecognized("invalid-config-default", "oxlint", 1),
        unrecognized("invalid-config-json", "oxlint", 1),
        e("no-files-matched-allowed-default", "nothing", 0, Some(0)),
        e("no-files-matched-allowed-json", "nothing", 0, Some(0)),
        e("no-files-matched-default", "nothing", 0, Some(0)),
        e("no-files-matched-json", "nothing", 0, Some(0)),
        e("nonexistent-path-default", "nothing", 0, Some(0)),
        e("nonexistent-path-json", "nothing", 0, Some(0)),
        e("one-error-default", "findings", 1, Some(4)).first(LINT_ERROR, Some(2), rule, DEBUGGER),
        e("one-error-default-agent-env", "findings", 1, None).first(
            LINT_ERROR,
            Some(2),
            rule,
            DEBUGGER,
        ),
        e("one-error-in-package-default", "findings", 1, Some(4)).first(
            LINT_ERROR,
            Some(2),
            rule,
            DEBUGGER,
        ),
        e("one-error-in-package-json", "findings", 1, Some(4)).first(
            LINT_ERROR,
            Some(2),
            rule,
            DEBUGGER,
        ),
        e("one-error-json", "findings", 1, Some(4)).first(LINT_ERROR, Some(2), rule, DEBUGGER),
        e("one-error-json-agent-env", "findings", 1, Some(4)).first(
            LINT_ERROR,
            Some(2),
            rule,
            DEBUGGER,
        ),
        e("version", "clean", 0, None),
        e("warning-only-default", "findings", 1, Some(4)).first(
            Some("packages/app/src/lint-warn.ts"),
            Some(2),
            "oxlint/eslint/eqeqeq",
            "Expected === and instead saw == (help: Prefer === operator)",
        ),
        e("warning-only-json", "findings", 1, Some(4)).first(
            Some("packages/app/src/lint-warn.ts"),
            Some(2),
            "oxlint/eslint/eqeqeq",
            "Expected === and instead saw == (help: Prefer === operator)",
        ),
    ];
    check_table(OXLINT, Adapter::Oxlint, &table);
}

#[test]
fn oxlint_recorded_finding_in_full() {
    let r = recording(OXLINT, "one-error-in-package-json");
    let output = ToolOutput {
        stdout: &r.stdout,
        stderr: &r.stderr,
        exit_code: r.exit_code,
    };
    let context = ParseContext {
        cwd: &r.cwd,
        files: None,
        root: "",
    };
    let finding = &Adapter::Oxlint.parse(&output, &context).findings[0];
    assert_eq!(finding.column.map(|c| c.get()), Some(3));
    assert_eq!(finding.severity, garita_core::report::Severity::Error);
    assert_eq!(finding.message, DEBUGGER);
    assert_eq!(
        finding
            .fix
            .as_deref()
            .map(garita_core::argv::join)
            .as_deref(),
        Some("oxlint --fix packages/app/src/lint-error.ts")
    );
    let invalid = recording(OXLINT, "invalid-config-json");
    let output = ToolOutput {
        stdout: &invalid.stdout,
        stderr: &invalid.stderr,
        exit_code: invalid.exit_code,
    };
    let parsed = Adapter::Oxlint.parse(&output, &context);
    assert_eq!(parsed.outcome, Outcome::Findings, "a bad config must block");
    assert_eq!(
        parsed.findings[0].message,
        "oxlint exited with code 1 with output garita does not recognise"
    );
    let notable = parsed.notable.join("\n");
    assert!(
        notable.contains("Failed to parse oxlint configuration file."),
        "{notable}"
    );
}

#[test]
fn oxfmt_recordings() {
    let rule = "oxfmt/unformatted";
    let bad = Some("packages/app/src/format-bad.ts");
    let bad2 = Some("packages/app/src/format-bad-2.ts");
    let table = [
        e("check-formatted", "clean", 0, Some(3)),
        e("check-formatted-in-package", "clean", 0, Some(3)),
        e("check-no-files-matched", "nothing", 0, Some(0)),
        e("check-no-files-matched-allowed", "nothing", 0, Some(0)),
        e("check-nonexistent-path", "nothing", 0, Some(0)),
        e("check-one-unformatted", "findings", 1, Some(4)).first(bad, None, rule, UNFORMATTED),
        e("check-one-unformatted-in-package", "findings", 1, Some(4)).first(
            bad,
            None,
            rule,
            UNFORMATTED,
        ),
        unrecognized("check-syntax-error", "oxfmt", 2),
        e("check-two-unformatted", "findings", 2, Some(5)).first(bad2, None, rule, UNFORMATTED),
        e("check-unknown-file-type-explicit", "nothing", 0, Some(0)),
        e("check-unknown-file-type-in-dir", "clean", 0, Some(3)),
        e("list-different-formatted", "clean", 0, None),
        e("list-different-formatted-in-package", "clean", 0, None),
        e("list-different-no-files-matched", "nothing", 0, Some(0)),
        e(
            "list-different-no-files-matched-allowed",
            "nothing",
            0,
            Some(0),
        ),
        e("list-different-nonexistent-path", "nothing", 0, Some(0)),
        e("list-different-one-unformatted", "findings", 1, None).first(
            bad,
            None,
            rule,
            UNFORMATTED,
        ),
        e(
            "list-different-one-unformatted-in-package",
            "findings",
            1,
            None,
        )
        .first(bad, None, rule, UNFORMATTED),
        unrecognized("list-different-syntax-error", "oxfmt", 2),
        e("list-different-two-unformatted", "findings", 2, None).first(
            bad2,
            None,
            rule,
            UNFORMATTED,
        ),
        e(
            "list-different-unknown-file-type-explicit",
            "nothing",
            0,
            Some(0),
        ),
        e("list-different-unknown-file-type-in-dir", "clean", 0, None),
        e("version", "crashed", 0, None),
    ];
    check_table(OXFMT, Adapter::Oxfmt, &table);
}

#[test]
fn oxfmt_list_mode_takes_the_passed_count() {
    let r = recording(OXFMT, "list-different-one-unformatted");
    let output = ToolOutput {
        stdout: &r.stdout,
        stderr: &r.stderr,
        exit_code: r.exit_code,
    };
    let context = ParseContext {
        cwd: &r.cwd,
        files: Some(7),
        root: "",
    };
    let parsed = Adapter::Oxfmt.parse(&output, &context);
    assert_eq!(parsed.examined.get(FILES), Some(&7));
    assert_eq!(
        parsed.findings[0]
            .fix
            .as_deref()
            .map(garita_core::argv::join)
            .as_deref(),
        Some("oxfmt packages/app/src/format-bad.ts")
    );
}

#[test]
fn oxfmt_no_files_message_in_a_task_log_is_nothing() {
    let cases = [
        "check-no-files-matched",
        "check-no-files-matched-allowed",
        "check-nonexistent-path",
        "list-different-no-files-matched",
        "list-different-no-files-matched-allowed",
        "list-different-nonexistent-path",
    ];
    for case in cases {
        let r = recording(OXFMT, case);
        let log = format!("{}{}", r.stdout, r.stderr);
        for exit in [0, 2] {
            let output = ToolOutput {
                stdout: &log,
                stderr: "",
                exit_code: Some(exit),
            };
            let context = ParseContext {
                cwd: &r.cwd,
                files: None,
                root: "",
            };
            let parsed = Adapter::Oxfmt.parse(&output, &context);
            let at = format!("{case} exit {exit}");
            assert_eq!(
                parsed.outcome.name(),
                "nothing",
                "{at}: {:?}",
                parsed.outcome
            );
            assert!(parsed.findings.is_empty(), "{at}: {:?}", parsed.findings);
            assert_eq!(parsed.examined.get(FILES), Some(&0), "{at}");
        }
    }
}

#[test]
fn oxfmt_a_sentence_in_the_output_is_never_a_file() {
    let sentence = "Expected at least one target file. All matched files may have been excluded by ignore rules.";
    let notice = "No config found, using defaults. Please add a config file.";
    let cwd = "pkg";
    for (stdout, exit) in [
        (format!("{sentence}\n"), 2),
        (format!("{notice}\nsrc/a.ts\n"), 1),
        (
            format!(
                "Checking formatting...\n\n{notice}\nsrc/a.ts (0ms)\n\nFormat issues found in above 1 files. Run without `--check` to fix.\n"
            ),
            1,
        ),
    ] {
        let output = ToolOutput {
            stdout: &stdout,
            stderr: "",
            exit_code: Some(exit),
        };
        let context = ParseContext {
            cwd,
            files: None,
            root: "",
        };
        let parsed = Adapter::Oxfmt.parse(&output, &context);
        for finding in &parsed.findings {
            let file = finding.file.as_deref().unwrap_or_default();
            assert!(!file.contains(". ") && !file.contains(sentence), "{file}");
            assert_eq!(file, "pkg/src/a.ts");
        }
    }
    let output = ToolOutput {
        stdout: "Something went wrong: bad config\n",
        stderr: "",
        exit_code: Some(2),
    };
    let parsed = Adapter::Oxfmt.parse(
        &output,
        &ParseContext {
            cwd,
            files: None,
            root: "",
        },
    );
    assert!(
        parsed
            .findings
            .iter()
            .all(|f| f.rule == "oxfmt/unrecognized-output")
    );
}

fn tsc_table(nonexistent: &'static str) -> Vec<Expect> {
    let ts2322 = "tsc/TS2322";
    let assign = "Type 'string' is not assignable to type 'number'.";
    let one = Some("packages/app/src/type-error.ts");
    let two = Some("packages/app/src/type-error-2.ts");
    let boolean = "Type 'number' is not assignable to type 'boolean'.";
    vec![
        e("clean", "clean", 0, None),
        e("clean-in-package", "clean", 0, None),
        e("errors-two-files", "findings", 2, None).first(two, Some(1), ts2322, boolean),
        e("extended-diagnostics", "clean", 0, None),
        e("list-files", "clean", 0, None),
        e("list-files-only", "clean", 0, None),
        e("nonexistent-project", "findings", 1, None).first(None, None, "tsc/TS5058", nonexistent),
        e("solution-build", "clean", 0, None),
        e("solution-build-with-errors", "findings", 2, None).first(two, Some(1), ts2322, boolean),
        e("solution-plain", "clean", 0, None),
        e("syntax-error", "findings", 1, None).first(
            Some("packages/app/src/syntax-error.ts"),
            Some(1),
            "tsc/TS1134",
            "Variable declaration expected.",
        ),
        e("type-error", "findings", 1, None).first(one, Some(1), ts2322, assign),
        e("type-error-in-package", "findings", 1, None).first(one, Some(1), ts2322, assign),
        e("type-error-multiline", "findings", 1, None).first(
            Some("packages/app/src/type-error-multiline.ts"),
            Some(5),
            ts2322,
            "to type 'Point'.\n  The types of 'label.text' are incompatible between these types.\n    Type 'number' is not assignable to type 'string'.",
        ),
        e("type-error-second-run", "findings", 1, None).first(one, Some(1), ts2322, assign),
        e("version", "clean", 0, None),
    ]
}

#[test]
fn tsc_recordings() {
    let table = tsc_table("The specified path does not exist: 'packages/missing'.");
    check_table(TSC, Adapter::Tsc, &table);
}

#[test]
fn tsgo_recordings() {
    let table = tsc_table("The specified path does not exist: '<WORKSPACE>/packages/missing'.");
    check_table(TSGO, Adapter::Tsc, &table);
}

#[test]
fn both_compilers_list_the_same_project_files() {
    for tool in [TSC, TSGO] {
        for case in ["list-files-only", "list-files"] {
            let r = recording(tool, case);
            assert_eq!(count_project_files(&r.stdout), 6, "{tool}/{case}");
        }
    }
}

#[test]
fn tsc_with_a_zero_count_ran_on_nothing() {
    let r = recording(TSC, "clean");
    let output = ToolOutput {
        stdout: &r.stdout,
        stderr: &r.stderr,
        exit_code: r.exit_code,
    };
    let context = ParseContext {
        cwd: &r.cwd,
        files: Some(0),
        root: "",
    };
    assert_eq!(
        Adapter::Tsc.parse(&output, &context).outcome,
        Outcome::Nothing
    );
}

/// What each turbo recording holds besides terminal output.
enum TurboExpect {
    /// `summary.json`: task ids with their exit codes, in the summary's order.
    Summary(&'static [(&'static str, i32)]),
    /// A `--dry=json` plan on stdout: task ids, no exit codes.
    Dry(&'static [&'static str]),
    /// Terminal output and logs only.
    NoSummary,
}

fn turbo_table() -> Vec<(&'static str, TurboExpect)> {
    use TurboExpect::{Dry, NoSummary, Summary};
    vec![
        ("affected-git-unchanged", NoSummary),
        ("affected-no-git", NoSummary),
        ("lint-check-all-cached", NoSummary),
        ("lint-check-all-passing", NoSummary),
        ("lint-check-continue", NoSummary),
        ("lint-check-default", NoSummary),
        (
            "lint-check-dry-json",
            Dry(&[
                "@fixture/app#lint:check",
                "@fixture/docs#lint:check",
                "@fixture/lib#lint:check",
            ]),
        ),
        ("lint-check-errors-only", NoSummary),
        ("lint-check-log-order-grouped", NoSummary),
        ("lint-check-log-order-stream", NoSummary),
        ("lint-check-log-prefix-none", NoSummary),
        (
            "lint-check-summarize",
            Summary(&[
                ("@fixture/app#lint:check", 0),
                ("@fixture/docs#lint:check", 0),
                ("@fixture/lib#lint:check", 1),
            ]),
        ),
        ("type-check-all-cached", NoSummary),
        ("type-check-all-passing", NoSummary),
        ("type-check-and-lint-check-all-passing", NoSummary),
        ("type-check-and-lint-check-two-failing", NoSummary),
        ("type-check-and-lint-check-two-failing-continue", NoSummary),
        ("type-check-continue", NoSummary),
        ("type-check-default", NoSummary),
        (
            "type-check-dry-json",
            Dry(&[
                "@fixture/app#type-check",
                "@fixture/docs#type-check",
                "@fixture/lib#type-check",
            ]),
        ),
        ("type-check-errors-only", NoSummary),
        ("type-check-log-order-grouped", NoSummary),
        ("type-check-log-order-stream", NoSummary),
        ("type-check-log-prefix-none", NoSummary),
        (
            "type-check-summarize",
            Summary(&[
                ("@fixture/app#type-check", 2),
                ("@fixture/lib#type-check", 0),
            ]),
        ),
        ("version", NoSummary),
    ]
}

#[test]
fn turbo_recordings() {
    let table = turbo_table();
    let expected: BTreeSet<String> = table.iter().map(|(c, _)| c.to_string()).collect();
    assert_eq!(expected.len(), table.len());
    assert_eq!(
        cases(TURBO),
        expected,
        "turbo cases and expectations differ"
    );
    for (case, expect) in &table {
        let dir = root().join(TURBO).join(case);
        let has_summary = dir.join("summary.json").exists();
        match expect {
            TurboExpect::Summary(tasks) => {
                let summary = turbo::parse_summary(&read(&dir.join("summary.json"))).unwrap();
                let got: Vec<_> = summary
                    .tasks
                    .iter()
                    .map(|t| (t.task_id.as_str(), t.exit_code.unwrap()))
                    .collect();
                assert_eq!(&got, tasks, "{case}");
                assert!(
                    summary
                        .tasks
                        .iter()
                        .all(|t| t.ran_fresh() && t.cache == CacheStatus::Miss)
                );
                assert!(
                    summary
                        .tasks
                        .iter()
                        .all(|t| t.start_time <= t.end_time && t.start_time.is_some())
                );
                assert_eq!(summary.attempted, Some(3), "{case}");
            }
            TurboExpect::Dry(tasks) => {
                assert!(!has_summary, "{case}");
                let summary = turbo::parse_summary(&read(&dir.join("stdout"))).unwrap();
                let got: Vec<_> = summary.tasks.iter().map(|t| t.task_id.as_str()).collect();
                assert_eq!(&got, tasks, "{case}");
                assert!(
                    summary
                        .tasks
                        .iter()
                        .all(|t| t.exit_code.is_none() && !t.ran_fresh())
                );
                assert_eq!(summary.exit_code, None, "{case}");
            }
            TurboExpect::NoSummary => assert!(!has_summary, "{case}"),
        }
        check_logs(&dir.join("logs"));
    }
}

/// Every recorded log loses only the package manager's lines.
fn check_logs(dir: &Path) {
    let Ok(packages) = fs::read_dir(dir.join("packages")) else {
        return;
    };
    for package in packages {
        for log in fs::read_dir(package.unwrap().path()).unwrap() {
            let path = log.unwrap().path();
            let raw = read(&path);
            let clean = turbo::clean_log(&raw);
            assert!(
                raw.starts_with("$ ") && !clean.starts_with("$ "),
                "{}",
                path.display()
            );
            assert!(!clean.contains("ELIFECYCLE"), "{}", path.display());
            let kept: Vec<&str> = raw
                .lines()
                .skip(1)
                .filter(|l| !l.starts_with("[ELIFECYCLE]"))
                .collect();
            assert_eq!(
                clean.lines().collect::<Vec<_>>(),
                kept,
                "{}",
                path.display()
            );
        }
    }
}

fn parse_task_log(case: &str, task: &turbo::Task, adapter: Adapter) -> Parsed {
    let log_file = task.log_file.as_deref().unwrap();
    let name = Path::new(log_file).file_name().unwrap();
    let path = root()
        .join(TURBO)
        .join(case)
        .join("logs")
        .join(&task.directory)
        .join(name);
    let raw = read(&path);
    let output = ToolOutput {
        stdout: turbo::clean_log(&raw),
        stderr: "",
        exit_code: task.exit_code,
    };
    let context = ParseContext {
        cwd: &task.directory,
        files: None,
        root: "",
    };
    adapter.parse(&output, &context)
}

#[test]
fn turbo_type_check_tasks_parse_per_package() {
    let case = "type-check-summarize";
    let summary =
        turbo::parse_summary(&read(&root().join(TURBO).join(case).join("summary.json"))).unwrap();
    let outcomes: Vec<_> = summary
        .tasks
        .iter()
        .map(|t| (t.directory.as_str(), parse_task_log(case, t, Adapter::Tsc)))
        .collect();
    let (dir, app) = &outcomes[0];
    assert_eq!(*dir, "packages/app");
    assert_eq!(app.outcome, Outcome::Findings);
    assert_eq!(
        app.findings[0].file.as_deref(),
        Some("packages/app/src/type-error.ts")
    );
    assert_eq!(app.findings[0].rule, "tsc/TS2322");
    assert_eq!(outcomes[1].1.outcome, Outcome::Clean);
}

#[test]
fn turbo_lint_logs_in_the_default_format_are_read_per_package() {
    let case = "lint-check-summarize";
    let summary =
        turbo::parse_summary(&read(&root().join(TURBO).join(case).join("summary.json"))).unwrap();
    let got: Vec<_> = summary
        .tasks
        .iter()
        .map(|task| {
            let parsed = parse_task_log(case, task, Adapter::Oxlint);
            let first = parsed.findings.first().map(|f| {
                (
                    f.severity,
                    f.rule.clone(),
                    f.file.clone(),
                    f.line.map(|l| l.get()),
                )
            });
            (task.directory.clone(), parsed.outcome.name(), first)
        })
        .collect();
    let finding = |severity, rule: &str, file: &str| {
        Some((severity, rule.to_string(), Some(file.to_string()), Some(2)))
    };
    use garita_core::report::Severity;
    assert_eq!(
        got,
        [
            ("packages/app".to_string(), "clean", None),
            (
                "packages/docs".to_string(),
                "findings",
                finding(
                    Severity::Warning,
                    "oxlint/eslint/eqeqeq",
                    "packages/docs/src/lint-warn.ts"
                )
            ),
            (
                "packages/lib".to_string(),
                "findings",
                finding(
                    Severity::Error,
                    "oxlint/eslint/no-debugger",
                    "packages/lib/src/lint-error.ts"
                )
            ),
        ]
    );
}

fn parse_recording(tool: &str, case: &str) -> Parsed {
    let r = recording(tool, case);
    let output = ToolOutput {
        stdout: &r.stdout,
        stderr: &r.stderr,
        exit_code: r.exit_code,
    };
    let context = ParseContext {
        cwd: &r.cwd,
        files: None,
        root: WORKSPACE,
    };
    Adapter::Cargo.parse(&output, &context)
}

#[test]
fn cargo_recordings() {
    let e0308 = "rustc/E0308";
    let mismatched = "mismatched types";
    let lib_warn = Some("crates/lib/src/warn.rs");
    let app_warn = Some("crates/app/src/warn.rs");
    let unused = "rustc/unused_variables";
    let table = [
        e("build-error-standalone", "findings", 1, None).first(
            Some("tools/solo/src/main.rs"),
            Some(3),
            e0308,
            mismatched,
        ),
        e("check-type-error", "findings", 1, None).first(lib_warn, Some(2), e0308, mismatched),
        e("clippy-clean", "clean", 0, None),
        e("clippy-deny-warnings", "findings", 1, None).first(
            lib_warn,
            Some(2),
            unused,
            "unused variable: `x`",
        ),
        e("clippy-deny-warnings-lints", "findings", 2, None).first(
            app_warn,
            Some(2),
            "clippy::needless_return",
            "unneeded `return` statement",
        ),
        e("clippy-in-package", "findings", 3, None).first(lib_warn, Some(2), unused, "unused"),
        e("clippy-short", "findings", 3, None).first(lib_warn, Some(2), unused, "unused"),
        e("clippy-warnings", "findings", 3, None).first(lib_warn, Some(2), unused, "unused"),
        unrecognized("no-manifest", "cargo", 101),
        e("test-compile-error", "findings", 1, None).first(lib_warn, Some(5), e0308, mismatched),
        e("test-fail", "findings", 2, None).first(
            None,
            None,
            "cargo/test-failed",
            "test `more::breaks` failed: assertion `left == right` failed: two doubled\n  left: 4\n right: 5",
        ),
        e("test-filter-matches-nothing", "nothing", 0, None),
        e("test-pass", "clean", 0, None),
        e("version", "crashed", 0, None),
    ];
    check_table(CARGO, Adapter::Cargo, &table);
}

#[test]
fn cargo_counts_packages_and_tests_it_ran() {
    use garita_core::adapter::{PACKAGES, TESTS};
    let counts = |case| {
        let parsed = parse_recording(CARGO, case);
        (
            parsed.examined.get(PACKAGES).copied(),
            parsed.examined.get(TESTS).copied(),
        )
    };
    assert_eq!(counts("clippy-clean"), (Some(2), None));
    assert_eq!(counts("test-pass"), (Some(2), Some(2)));
    assert_eq!(counts("test-fail"), (Some(2), Some(4)));
    assert_eq!(counts("test-filter-matches-nothing"), (Some(2), Some(0)));
}

#[test]
fn cargo_recorded_findings_in_full() {
    let parsed = parse_recording(CARGO, "clippy-warnings");
    let shown: Vec<_> = parsed
        .findings
        .iter()
        .map(|f| {
            (
                f.severity,
                f.rule.as_str(),
                f.file.as_deref().unwrap_or_default(),
                f.line.map(|n| n.get()),
                f.column.map(|n| n.get()),
            )
        })
        .collect();
    let warning = garita_core::report::Severity::Warning;
    assert_eq!(
        shown,
        [
            (
                warning,
                "rustc/unused_variables",
                "crates/lib/src/warn.rs",
                Some(2),
                Some(9)
            ),
            (
                warning,
                "clippy::needless_return",
                "crates/app/src/warn.rs",
                Some(2),
                Some(5)
            ),
            (
                warning,
                "clippy::ptr_arg",
                "crates/app/src/warn.rs",
                Some(1),
                Some(17)
            ),
        ]
    );
    let failed = parse_recording(CARGO, "test-fail");
    assert_eq!(
        failed.findings[1].message,
        "test `more::panics` failed: on purpose"
    );
    let deny = parse_recording(CARGO, "clippy-deny-warnings");
    assert!(
        deny.findings
            .iter()
            .all(|f| f.severity == garita_core::report::Severity::Error)
    );
}

#[test]
fn cargo_paths_are_the_tools_own_when_the_root_is_unknown() {
    let r = recording(CARGO, "build-error-standalone");
    let output = ToolOutput {
        stdout: &r.stdout,
        stderr: &r.stderr,
        exit_code: r.exit_code,
    };
    let context = ParseContext {
        cwd: &r.cwd,
        files: None,
        root: "",
    };
    let parsed = Adapter::Cargo.parse(&output, &context);
    assert_eq!(
        parsed.findings[0].file.as_deref(),
        Some("tools/solo/src/main.rs")
    );
}

/// A Vitest recording parsed as the engine does: from the report file when the case holds one,
/// as Vitest 5 writes by default, else from stdout as a runner's task log is read.
fn parse_vitest(tool: &str, case: &str) -> Parsed {
    let r = recording(tool, case);
    let file = root().join(tool).join(case).join("report.json");
    let report = file
        .exists()
        .then(|| read(&file).replace(WORKSPACE, "/workspace"));
    let stdout = r.stdout.replace(WORKSPACE, "/workspace");
    let output = ToolOutput {
        stdout: &stdout,
        stderr: &r.stderr,
        exit_code: r.exit_code,
    };
    let context = ParseContext {
        cwd: &r.cwd,
        files: None,
        root: "/workspace",
    };
    match &report {
        Some(text) => Adapter::Vitest.parse_report(Ok(text), &output, &context),
        None => Adapter::Vitest.parse(&output, &context),
    }
}

#[test]
fn vitest_recordings() {
    let failed = "vitest/test-failed";
    let math = Some("packages/app/src/math.test.ts");
    let assertion = "math subtracts: AssertionError: expected 2 to be 1 // Object.is equality";
    let table = [
        e("console-output", "clean", 0, Some(2)),
        e("import-error", "findings", 1, Some(2)).first(
            Some("packages/lib/src/broken.test.ts"),
            None,
            "vitest/file-failed",
            "The test file failed: cannot load this module",
        ),
        e("no-test-files", "nothing", 0, Some(0)),
        e("no-test-files-allowed", "nothing", 0, Some(0)),
        e("no-test-matched-name", "nothing", 0, Some(2)),
        e("one-failing", "findings", 1, Some(2)).first(math, Some(9), failed, assertion),
        e("one-failing-in-package", "findings", 1, Some(1)).first(math, Some(9), failed, assertion),
        e("one-failing-with-location", "findings", 1, Some(2)).first(
            math,
            Some(9),
            failed,
            assertion,
        ),
        e("output-file", "findings", 1, Some(1)).first(math, Some(9), failed, assertion),
        e("passing-in-package", "clean", 0, Some(1)),
        e("version", "clean", 0, None),
    ];
    for tool in [VITEST4, VITEST5] {
        let listed: BTreeSet<String> = table.iter().map(|x| x.case.to_string()).collect();
        assert_eq!(cases(tool), listed, "{tool}");
        for x in &table {
            assert_case(tool, x, &parse_vitest(tool, x.case));
        }
    }
}

#[test]
fn vitest_5_stdout_alone_is_not_a_report() {
    let r = recording(VITEST5, "one-failing-in-package");
    assert!(r.stdout.contains("JSON report written to"), "{}", r.stdout);
    let output = ToolOutput {
        stdout: &r.stdout,
        stderr: &r.stderr,
        exit_code: r.exit_code,
    };
    let parsed = Adapter::Vitest.parse(&output, &ParseContext::default());
    assert_eq!(
        parsed.outcome,
        Outcome::Findings,
        "the exit code still blocks"
    );
    assert_eq!(parsed.findings[0].rule, "vitest/unrecognized-output");
    let passed = recording(VITEST5, "passing-in-package");
    let output = ToolOutput {
        stdout: &passed.stdout,
        stderr: &passed.stderr,
        exit_code: passed.exit_code,
    };
    let Outcome::Crashed { reason } = Adapter::Vitest
        .parse_report(
            Err("it wrote no JSON report"),
            &output,
            &ParseContext::default(),
        )
        .outcome
    else {
        panic!()
    };
    assert!(reason.contains("no JSON report"), "{reason}");
}
