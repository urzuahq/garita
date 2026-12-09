use serde::Deserialize;

use super::path::{is_absolute, under_root};
use super::{
    Outcome, ParseContext, Parsed, ToolFinding, ToolOutput, clip, examined_files, nonzero, notable,
    rebase,
};
use crate::report::Severity;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Report {
    test_results: Vec<FileResult>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct FileResult {
    name: String,
    #[serde(default)]
    status: String,
    #[serde(default)]
    message: String,
    #[serde(default)]
    assertion_results: Vec<Assertion>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Assertion {
    #[serde(default)]
    full_name: String,
    #[serde(default)]
    title: String,
    #[serde(default)]
    status: String,
    #[serde(default)]
    failure_messages: Vec<String>,
    #[serde(default)]
    location: Option<Location>,
}

#[derive(Deserialize)]
struct Location {
    line: u64,
}

/// Parses Vitest's JSON reporter as a task behind a runner printed it: the last JSON value on a
/// line of its own that has `testResults`, so a test's own output before the report is skipped.
/// A zero exit with no report is a pass, since the task may run another tool (RFC-2 §5).
pub fn parse(output: &ToolOutput<'_>, context: &ParseContext<'_>) -> Parsed {
    let Some(exit) = output.exit_code else {
        return Parsed::killed();
    };
    match last_report(output.stdout) {
        Some(report) => read(report, context),
        None if exit == 0 => Parsed::from_findings(Vec::new(), None),
        None => Parsed::unrecognized("vitest", exit, output),
    }
}

/// Parses the JSON report Vitest wrote to the file garita named: `report` is the file's text, or
/// why it could not be read. What Vitest printed is never read as a report, only kept as notes.
pub fn parse_file(
    report: Result<&str, &str>,
    output: &ToolOutput<'_>,
    context: &ParseContext<'_>,
) -> Parsed {
    let Some(exit) = output.exit_code else {
        return Parsed::killed();
    };
    let report = report.map_err(str::to_string).and_then(|text| {
        serde_json::from_str::<Report>(text)
            .map_err(|e| format!("its JSON report did not parse: {e}"))
    });
    match report {
        Ok(report) => read(report, context),
        Err(reason) => unreadable(&reason, output, exit),
    }
}

fn read(report: Report, context: &ParseContext<'_>) -> Parsed {
    let files = u64::try_from(report.test_results.len()).unwrap_or(u64::MAX);
    let mut ran = 0_u64;
    let mut findings = Vec::new();
    for result in report.test_results {
        let file = (!result.name.trim().is_empty()).then(|| locate(&result.name, context));
        let mut failed_tests = 0;
        for test in &result.assertion_results {
            match test.status.as_str() {
                "passed" => ran += 1,
                "failed" => {
                    ran += 1;
                    failed_tests += 1;
                    findings.push(test_failed(test, &result.name, file.as_deref()));
                }
                _ => {}
            }
        }
        let message = first_line(&result.message);
        if !message.is_empty() || (result.status == "failed" && failed_tests == 0) {
            findings.push(file_failed(file.as_deref(), message));
        }
    }
    let outcome = if !findings.is_empty() {
        Outcome::Findings
    } else if ran == 0 {
        Outcome::Nothing
    } else {
        Outcome::Clean
    };
    Parsed {
        outcome,
        findings,
        examined: examined_files(Some(files)),
        notable: Vec::new(),
    }
}

/// A test file's repository-relative path: Vitest names it absolute, else relative to its cwd.
fn locate(name: &str, context: &ParseContext<'_>) -> String {
    let name = name.replace('\\', "/");
    if is_absolute(&name) && !context.root.is_empty() {
        under_root(context.root, &name)
    } else {
        rebase(context.cwd, &name)
    }
}

fn last_report(stdout: &str) -> Option<Report> {
    let mut offset = 0;
    let mut found = None;
    for line in stdout.split_inclusive('\n') {
        if line.trim_start().starts_with('{') {
            let rest = stdout.get(offset..)?;
            let first = serde_json::Deserializer::from_str(rest)
                .into_iter::<Report>()
                .next();
            if let Some(Ok(report)) = first {
                found = Some(report);
            }
        }
        offset += line.len();
    }
    found
}

fn test_failed(test: &Assertion, name: &str, file: Option<&str>) -> ToolFinding {
    let full_name = if test.full_name.trim().is_empty() {
        test.title.trim()
    } else {
        test.full_name.trim()
    };
    let reason = test
        .failure_messages
        .first()
        .map(|m| first_line(m))
        .unwrap_or_default();
    let message = if reason.is_empty() {
        format!("{full_name}: failed")
    } else {
        format!("{full_name}: {reason}")
    };
    let line = test
        .failure_messages
        .first()
        .and_then(|m| stack_line(m, name))
        .or_else(|| test.location.as_ref().and_then(|l| nonzero(l.line)));
    ToolFinding {
        severity: Severity::Error,
        rule: "vitest/test-failed".to_string(),
        file: file.map(str::to_string),
        line,
        column: None,
        message,
        fix: None,
    }
}

fn file_failed(file: Option<&str>, reason: &str) -> ToolFinding {
    let message = if reason.is_empty() {
        "The test file did not finish".to_string()
    } else {
        format!("The test file failed: {reason}")
    };
    ToolFinding {
        severity: Severity::Error,
        rule: "vitest/file-failed".to_string(),
        file: file.map(str::to_string),
        line: None,
        column: None,
        message,
        fix: None,
    }
}

fn first_line(text: &str) -> &str {
    clip(
        text.lines()
            .map(str::trim)
            .find(|l| !l.is_empty())
            .unwrap_or(""),
    )
}

/// The line of the first stack frame in the test file itself: `<name>:<line>:<column>`.
fn stack_line(message: &str, name: &str) -> Option<std::num::NonZeroU64> {
    if name.is_empty() {
        return None;
    }
    let needle = format!("{name}:");
    message.match_indices(&needle).find_map(|(at, _)| {
        let rest = message.get(at + needle.len()..)?;
        let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
        if digits == 0 || digits > 19 || !rest.get(digits..)?.starts_with(':') {
            return None;
        }
        nonzero(rest.get(..digits)?.parse().ok()?)
    })
}

/// Exit 0 without a report is a crash; any other exit is the tool's own verdict.
fn unreadable(reason: &str, output: &ToolOutput<'_>, exit: i32) -> Parsed {
    let mut parsed = if exit == 0 {
        Parsed::crashed(format!("exited 0, but {reason}"))
    } else {
        Parsed::unrecognized("vitest", exit, output)
    };
    parsed.notable = std::iter::once(format!("vitest: {reason}"))
        .chain(notable(output.stderr, output.stdout))
        .collect();
    parsed
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::adapter::{Adapter, FILES};

    fn report(results: &str) -> String {
        format!("{{\"numTotalTests\":1,\"success\":false,\"testResults\":[{results}]}}\n")
    }

    fn output(stdout: &str, exit: Option<i32>) -> ToolOutput<'_> {
        ToolOutput {
            stdout,
            stderr: "",
            exit_code: exit,
        }
    }

    fn context(cwd: &str) -> ParseContext<'_> {
        ParseContext {
            cwd,
            files: None,
            root: "/repo",
        }
    }

    fn run(stdout: &str, exit: Option<i32>, cwd: &str) -> Parsed {
        Adapter::Vitest.parse(&output(stdout, exit), &context(cwd))
    }

    fn from_file(report: Result<&str, &str>, stdout: &str, exit: Option<i32>) -> Parsed {
        Adapter::Vitest.parse_report(report, &output(stdout, exit), &context(""))
    }

    const FAILING: &str = r#"{"name":"/repo/packages/app/src/a.test.ts","status":"failed","message":"","assertionResults":[
        {"fullName":"math adds","title":"adds","status":"passed","failureMessages":[]},
        {"fullName":"math subtracts","title":"subtracts","status":"failed","failureMessages":["AssertionError: expected 2 to be 1\n    at /repo/packages/app/src/a.test.ts:9:19\n    at file:///repo/node_modules/x.js:1:1"]}]}"#;
    const PASSING: &str = r#"{"name":"/repo/a.test.ts","status":"passed","assertionResults":[{"fullName":"t","status":"passed"}]}"#;

    #[test]
    fn a_failed_test_is_an_error_at_its_stack_line() {
        let parsed = run(&report(FAILING), Some(1), "packages/app");
        assert_eq!(parsed.outcome, Outcome::Findings);
        assert_eq!(parsed.examined.get(FILES), Some(&1));
        let [f] = parsed.findings.as_slice() else {
            panic!("{:?}", parsed.findings)
        };
        assert_eq!(f.severity, Severity::Error);
        assert_eq!(f.rule, "vitest/test-failed");
        assert_eq!(f.file.as_deref(), Some("packages/app/src/a.test.ts"));
        assert_eq!(f.line.map(|l| l.get()), Some(9));
        assert_eq!(
            f.message,
            "math subtracts: AssertionError: expected 2 to be 1"
        );
    }

    #[test]
    fn a_file_outside_the_repository_keeps_its_absolute_path() {
        let results = FAILING.replace("/repo/packages", "/elsewhere/packages");
        let parsed = run(&report(&results), Some(1), "packages/app");
        assert_eq!(
            parsed.findings[0].file.as_deref(),
            Some("/elsewhere/packages/app/src/a.test.ts")
        );
        let sibling = FAILING.replace("/repo/packages", "/repo2/packages");
        let parsed = run(&report(&sibling), Some(1), "");
        assert_eq!(
            parsed.findings[0].file.as_deref(),
            Some("/repo2/packages/app/src/a.test.ts")
        );
    }

    #[test]
    fn a_relative_name_is_rebased_onto_the_cwd() {
        let results = r#"{"name":"src/a.test.ts","status":"failed","assertionResults":[
            {"fullName":"t","status":"failed","failureMessages":["boom"],"location":{"line":4,"column":3}}]}"#;
        let parsed = run(&report(results), Some(1), "packages/app");
        assert_eq!(
            parsed.findings[0].file.as_deref(),
            Some("packages/app/src/a.test.ts")
        );
        assert_eq!(parsed.findings[0].line.map(|l| l.get()), Some(4));
        assert_eq!(parsed.findings[0].message, "t: boom");
    }

    #[test]
    fn a_file_that_fails_to_load_is_a_finding() {
        let results = r#"{"name":"/r/a.test.ts","status":"failed","message":"cannot load\nmore","assertionResults":[]}"#;
        let parsed = run(&report(results), Some(1), "");
        assert_eq!(parsed.outcome, Outcome::Findings);
        assert_eq!(parsed.findings[0].rule, "vitest/file-failed");
        assert_eq!(
            parsed.findings[0].message,
            "The test file failed: cannot load"
        );
        let unfinished =
            r#"{"name":"/r/a.test.ts","status":"failed","message":"","assertionResults":[]}"#;
        let parsed = run(&report(unfinished), Some(1), "");
        assert_eq!(parsed.findings[0].message, "The test file did not finish");
    }

    #[test]
    fn no_files_or_no_tests_run_is_nothing() {
        let none = run(&report(""), Some(1), "");
        assert_eq!(none.outcome, Outcome::Nothing);
        assert_eq!(none.examined.get(FILES), Some(&0));
        let skipped = r#"{"name":"/r/a.test.ts","status":"passed","assertionResults":[{"fullName":"t","status":"skipped"},{"fullName":"u","status":"todo"}]}"#;
        let parsed = run(&report(skipped), Some(0), "");
        assert_eq!(parsed.outcome, Outcome::Nothing);
        assert_eq!(parsed.examined.get(FILES), Some(&1));
    }

    #[test]
    fn a_passing_run_is_clean_and_a_failing_exit_still_blocks() {
        assert_eq!(run(&report(PASSING), Some(0), "").outcome, Outcome::Clean);
        let parsed = run(&report(PASSING), Some(1), "");
        assert_eq!(parsed.outcome, Outcome::Findings);
        assert_eq!(parsed.findings[0].rule, "vitest/failed");
    }

    #[test]
    fn on_stdout_the_last_report_is_read() {
        let stdout = format!(
            " RUN  v4\n{{\"looks\": \"like json\"}}\n{}{}",
            report(PASSING),
            report(FAILING)
        );
        assert_eq!(run(&stdout, Some(1), "").findings.len(), 1);
        let injected = format!("{}{}", report(FAILING), report(""));
        assert_eq!(run(&injected, Some(1), "").outcome, Outcome::Nothing);
    }

    #[test]
    fn on_stdout_output_without_a_report_passes_only_on_a_zero_exit() {
        assert!(matches!(run("", None, "").outcome, Outcome::Crashed { .. }));
        let other = run(" ✓ a.test.ts (1 test)\n", Some(0), "");
        assert_eq!(other.outcome, Outcome::Clean);
        assert!(other.examined.is_empty());
        let parsed = run("{\"testResults\": [", Some(1), "");
        assert_eq!(parsed.findings[0].rule, "vitest/unrecognized-output");
    }

    #[test]
    fn a_report_file_is_read_and_stdout_is_never_the_report() {
        let parsed = from_file(Ok(&report(FAILING)), "", Some(1));
        assert_eq!(parsed.findings[0].rule, "vitest/test-failed");
        let fake = format!("{}JSON report written to /tmp/fake.json\n", report(PASSING));
        let Outcome::Crashed { reason } =
            from_file(Err("it wrote no report"), &fake, Some(0)).outcome
        else {
            panic!()
        };
        assert_eq!(reason, "exited 0, but it wrote no report");
        let failed = from_file(Err("it wrote no report"), &fake, Some(1));
        assert_eq!(failed.findings[0].rule, "vitest/unrecognized-output");
    }

    #[test]
    fn a_report_file_that_does_not_parse_says_so_and_keeps_what_vitest_printed() {
        let parsed = from_file(Ok("{\"testResults\": ["), "Error: config broke\n", Some(0));
        let Outcome::Crashed { reason } = &parsed.outcome else {
            panic!("{:?}", parsed.outcome)
        };
        assert!(
            reason.starts_with("exited 0, but its JSON report did not parse"),
            "{reason}"
        );
        assert!(!reason.contains("--reporter"), "{reason}");
        assert!(
            parsed.notable.iter().any(|l| l.contains("config broke")),
            "{:?}",
            parsed.notable
        );
        let prose = from_file(Ok(&format!("RUN v4\n{}", report(PASSING))), "", Some(0));
        assert!(matches!(prose.outcome, Outcome::Crashed { .. }));
    }

    #[test]
    fn a_stack_line_needs_line_and_column() {
        assert_eq!(
            stack_line("at /a.ts:12:3", "/a.ts").map(|l| l.get()),
            Some(12)
        );
        assert_eq!(
            stack_line("at /a.ts:x at /a.ts:7:1", "/a.ts").map(|l| l.get()),
            Some(7)
        );
        assert_eq!(stack_line("at /a.tsx:7:1", "/a.ts"), None);
        assert_eq!(stack_line("at /a.ts:7", "/a.ts"), None);
        assert_eq!(stack_line("at :7:1", ""), None);
    }
}
