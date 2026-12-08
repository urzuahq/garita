use serde::Deserialize;

use super::{
    Outcome, ParseContext, Parsed, ToolFinding, ToolOutput, clip, examined_files, nonzero, rebase,
};
use crate::report::Severity;

const WRITTEN: &str = "JSON report written to ";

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

/// The file Vitest says it wrote its JSON report to, as it printed it. Vitest 5 writes the report
/// to a file by default, and every version does with `--outputFile`.
pub fn report_file(stdout: &str) -> Option<&str> {
    stdout
        .lines()
        .filter_map(|l| l.trim().strip_prefix(WRITTEN))
        .map(str::trim)
        .rfind(|p| !p.is_empty())
}

/// Parses Vitest's JSON reporter: the first JSON value on a line of its own that has
/// `testResults`, which another reporter's prose may precede.
pub fn parse(output: &ToolOutput<'_>, context: &ParseContext<'_>) -> Parsed {
    let Some(exit) = output.exit_code else {
        return Parsed::killed();
    };
    let Some(report) = find_report(output.stdout) else {
        return unreadable(output, exit);
    };
    let files = u64::try_from(report.test_results.len()).unwrap_or(u64::MAX);
    let mut ran = 0_u64;
    let mut findings = Vec::new();
    for result in report.test_results {
        let file = (!result.name.trim().is_empty()).then(|| rebase(context.cwd, &result.name));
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

fn find_report(stdout: &str) -> Option<Report> {
    let mut offset = 0;
    for line in stdout.split_inclusive('\n') {
        if line.trim_start().starts_with('{') {
            let rest = stdout.get(offset..)?;
            let first = serde_json::Deserializer::from_str(rest)
                .into_iter::<Report>()
                .next();
            if let Some(Ok(report)) = first {
                return Some(report);
            }
        }
        offset += line.len();
    }
    None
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
fn unreadable(output: &ToolOutput<'_>, exit: i32) -> Parsed {
    if exit != 0 {
        return Parsed::unrecognized("vitest", exit, output);
    }
    if report_file(output.stdout).is_some() {
        Parsed::crashed("vitest exited 0 and wrote its JSON report to a file garita did not read")
    } else {
        Parsed::crashed("vitest exited 0 without a JSON report; run it with `--reporter=json`")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::adapter::{Adapter, FILES};

    fn report(results: &str) -> String {
        format!("{{\"numTotalTests\":1,\"success\":false,\"testResults\":[{results}]}}\n")
    }

    fn run(stdout: &str, exit: Option<i32>, cwd: &str) -> Parsed {
        let output = ToolOutput {
            stdout,
            stderr: "",
            exit_code: exit,
        };
        Adapter::Vitest.parse(&output, &ParseContext { cwd, files: None })
    }

    const FAILING: &str = r#"{"name":"/repo/packages/app/src/a.test.ts","status":"failed","message":"","assertionResults":[
        {"fullName":"math adds","title":"adds","status":"passed","failureMessages":[]},
        {"fullName":"math subtracts","title":"subtracts","status":"failed","failureMessages":["AssertionError: expected 2 to be 1\n    at /repo/packages/app/src/a.test.ts:9:19\n    at file:///repo/node_modules/x.js:1:1"]}]}"#;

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
        assert_eq!(f.file.as_deref(), Some("/repo/packages/app/src/a.test.ts"));
        assert_eq!(f.line.map(|l| l.get()), Some(9));
        assert_eq!(
            f.message,
            "math subtracts: AssertionError: expected 2 to be 1"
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
        let passing = r#"{"name":"/r/a.test.ts","status":"passed","assertionResults":[{"fullName":"t","status":"passed"}]}"#;
        assert_eq!(run(&report(passing), Some(0), "").outcome, Outcome::Clean);
        let parsed = run(&report(passing), Some(1), "");
        assert_eq!(parsed.outcome, Outcome::Findings);
        assert_eq!(parsed.findings[0].rule, "vitest/failed");
    }

    #[test]
    fn prose_before_the_report_and_json_that_is_not_one_are_skipped() {
        let stdout = format!(
            " RUN  v4\n{{\"looks\": \"like json\"}}\n{}",
            report(FAILING)
        );
        assert_eq!(run(&stdout, Some(1), "").findings.len(), 1);
    }

    #[test]
    fn output_without_a_report_is_a_crash_or_the_tools_verdict() {
        assert!(matches!(run("", None, "").outcome, Outcome::Crashed { .. }));
        assert!(matches!(
            run(" ✓ a.test.ts (1 test)\n", Some(0), "").outcome,
            Outcome::Crashed { .. }
        ));
        let parsed = run("{\"testResults\": [", Some(1), "");
        assert_eq!(parsed.findings[0].rule, "vitest/unrecognized-output");
        let Outcome::Crashed { reason } =
            run("JSON report written to /r/x.json\n", Some(0), "").outcome
        else {
            panic!()
        };
        assert!(reason.contains("did not read"), "{reason}");
    }

    #[test]
    fn report_file_is_the_last_path_vitest_printed() {
        assert_eq!(
            report_file("JSON report written to /r/a.json\n"),
            Some("/r/a.json")
        );
        assert_eq!(
            report_file("JSON report written to /r/a.json\nJSON report written to b.json\n"),
            Some("b.json")
        );
        assert_eq!(report_file("{\"testResults\":[]}\n"), None);
        assert_eq!(report_file("JSON report written to \n"), None);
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
