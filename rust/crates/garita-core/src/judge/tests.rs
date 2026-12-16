use std::time::Duration;

use super::*;
use crate::policy::{Facts, Judged, PathSource, answer};

const COMMIT: &str = "5d41402abc4b2a76b9719d911017c592a3f0b2c1";

fn config(yaml: &str) -> Config {
    Config::parse(&format!("schema_version: 1\nchecks:\n{yaml}")).unwrap()
}

fn urzua(globs: &str) -> SessionCheck {
    let c = config(&format!(
        "  records:\n    native: urzua\n    globs: {globs}\n"
    ));
    session_checks(&c).remove(0)
}

fn exited(code: i32, stdout: &str) -> Raw {
    Raw::Exited {
        code,
        stdout: stdout.to_string(),
        version: None,
    }
}

fn report(findings: &str, examined: u64) -> String {
    format!(
        r#"{{"status":"pass","blocking":false,"next_action":null,"next_action_reason":null,"next_action_inputs":[],"findings":[{findings}],"examined":{{"records":{examined}}}}}"#
    )
}

fn failed(raw: Raw) -> Failed {
    reported(&read_run(&urzua("[\"docs/**\"]"), 1, raw))
}

/// The failure a run gave, or the warning it carried with the findings it read.
fn reported(read: &RunRead) -> Failed {
    match read {
        Err(failed) => failed.clone(),
        Ok(read) => read.warning.clone().expect("a failure or a warning"),
    }
}

fn clean(read: &RunRead) -> bool {
    read.as_ref().is_ok_and(|r| r.warning.is_none())
}

fn failure(raw: Raw) -> Failure {
    failed(raw).failure
}

#[test]
fn rfc_13_s5_a_check_that_cannot_run_is_a_warning_and_gives_no_cause() {
    let check = urzua("[\"docs/**\"]");
    for raw in [
        Raw::Missing("no such file".into()),
        Raw::Killed("was killed by signal 9".into()),
        Raw::TimedOut,
        Raw::Unavailable("no runner".into()),
        Raw::Failed(Failure::NotRun, "no describe".into()),
        exited(2, &report("", 1)),
        exited(0, "not json"),
        exited(0, &report("", 0)),
        exited(0, &report("", 1).replacen('{', "{\"schema_version\":2,", 1)),
        exited(0, &report("", 1).replace("\"pass\"", "\"not-run\"")),
    ] {
        let read = read_run(&check, 1, raw.clone());
        let failed = reported(&read);
        assert_eq!(failed.severity, Severity::Warning, "{raw:?}");
        assert!(!failed.refuses(), "{raw:?}");
        assert!(causes_of(&check, "docs/a.md", &read, &["docs/a.md"]).is_empty());
    }
}

#[test]
fn rfc_1_s1_a_non_zero_exit_garita_cannot_read_refuses() {
    let check = urzua("[\"docs/**\"]");
    let error = r#"{"rule":"e","severity":"error","file":"docs/a.md","message":"m"}"#;
    let blocks_quietly = report("", 1)
        .replace("\"pass\"", "\"findings-present\"")
        .replace("\"blocking\":false", "\"blocking\":true");
    let quiet_errors = report(error, 0).replace("\"blocking\":false", "\"blocking\":true");
    for (raw, expected) in [
        (exited(1, ""), Failure::Unreadable),
        (exited(1, &blocks_quietly), Failure::Unreadable),
        (exited(1, &report(error, 1)), Failure::Unreadable),
        (exited(139, &report("", 1)), Failure::Crashed),
        (exited(-1, ""), Failure::Crashed),
        (exited(1, &quiet_errors), Failure::Quiet),
    ] {
        let read = read_run(&check, 1, raw.clone());
        let failed = read.as_ref().unwrap_err();
        assert_eq!(
            (failed.failure, failed.severity),
            (expected, Severity::Error),
            "{raw:?}"
        );
        let causes = causes_of(&check, "docs/a.md", &read, &["docs/a.md"]);
        assert_eq!(causes.len(), 1, "{raw:?}");
        assert_eq!(causes[0].rule, format!("garita/{}", expected.rule()));
    }
}

#[test]
fn rfc_13_s5_each_failure_has_its_reason() {
    assert_eq!(
        failure(Raw::Missing("no such file".into())),
        Failure::Missing
    );
    assert_eq!(
        failure(Raw::Killed("was killed by signal 9".into())),
        Failure::Crashed
    );
    assert_eq!(failure(exited(139, &report("", 1))), Failure::Crashed);
    assert_eq!(failure(Raw::TimedOut), Failure::Timeout);
    assert_eq!(failure(exited(0, "not json")), Failure::Unreadable);
    assert_eq!(failure(exited(0, "{}")), Failure::Unreadable);
    assert_eq!(failure(exited(1, "")), Failure::Unreadable);
    assert_eq!(failure(exited(2, &report("", 1))), Failure::NotRun);
    assert_eq!(
        failure(exited(0, &report("", 1).replace("\"pass\"", "\"not-run\""))),
        Failure::NotRun
    );
    assert_eq!(
        failure(Raw::Unavailable("no runner".into())),
        Failure::NotRun
    );
    let unknown_severity = r#"{"rule":"r","severity":"fatal","file":"docs/a.md","message":"m"}"#;
    assert_eq!(
        failure(exited(1, &report(unknown_severity, 1))),
        Failure::Unknown
    );
    let bad_needs = r#"{"rule":"r","severity":"error","message":"m","needs":{"group":"g","logins":[],"resolved_at":"main"}}"#;
    assert_eq!(failure(exited(1, &report(bad_needs, 1))), Failure::Unknown);
    let newer = report("", 1).replacen('{', "{\"schema_version\":2,", 1);
    assert_eq!(failure(exited(0, &newer)), Failure::Unknown);
    let contract = report("", 1).replacen('{', "{\"tool\":{\"contract_version\":\"9.0\"},", 1);
    assert_eq!(failure(exited(0, &contract)), Failure::Unknown);
    let names: Vec<&str> = [
        Failure::Missing,
        Failure::Crashed,
        Failure::Timeout,
        Failure::Unreadable,
        Failure::NotRun,
        Failure::Unknown,
    ]
    .map(Failure::rule)
    .to_vec();
    assert_eq!(
        names,
        [
            "check-missing",
            "check-crashed",
            "check-timeout",
            "check-unreadable",
            "check-not-run",
            "check-unknown"
        ]
    );
}

#[test]
fn rfc_13_s5_unreadable_output_from_a_zero_exit_is_not_clean_in_session() {
    assert_eq!(failure(exited(0, "")), Failure::Unreadable);
}

#[test]
fn rfc_13_s2_nothing_is_quiet_in_session() {
    assert_eq!(failure(exited(0, &report("", 0))), Failure::Quiet);
    let check = urzua("[\"docs/**\"]");
    assert_eq!(
        reported(&read_run(&check, 2, exited(0, &report("", 1)))).failure,
        Failure::Quiet
    );
    assert!(clean(&read_run(&check, 2, exited(0, &report("", 2)))));
    let units = report("", 0).replace(r#"{"records":0}"#, r#"{"records":0,"links":3}"#);
    assert_eq!(failure(exited(0, &units)), Failure::Quiet);
    let paths = report("", 0).replace(r#"{"records":0}"#, r#"{"paths":1,"records":0}"#);
    assert!(clean(&read_run(&check, 1, exited(0, &paths))));
}

#[test]
fn rfc_7_s5_the_status_word_is_the_tools_and_blocking_decides() {
    let with = |status: &str| report("", 1).replace("\"pass\"", &format!("\"{status}\""));
    let check = urzua("[\"docs/**\"]");
    for status in ["ok", "warn", "findings-present"] {
        assert!(
            read_run(&check, 1, exited(0, &with(status))).is_ok(),
            "{status}"
        );
    }
    let blocking = |code: i32, findings: &str| {
        let text = report(findings, 1)
            .replace("\"pass\"", "\"findings-present\"")
            .replace("\"blocking\":false", "\"blocking\":true");
        read_run(&check, 1, exited(code, &text))
    };
    let error = r#"{"rule":"e","severity":"error","file":"docs/a.md","message":"m"}"#;
    assert!(blocking(1, error).is_ok());
    assert_eq!(blocking(1, "").unwrap_err().failure, Failure::Unreadable);
    for findings in ["", error] {
        let failed = blocking(0, findings).unwrap_err();
        assert_eq!(
            (failed.failure, failed.severity),
            (Failure::Unreadable, Severity::Error),
            "it blocks and exits 0, so RFC-13 §5 refuses it: {findings:?}"
        );
        let read = blocking(0, findings);
        let causes = causes_of(&check, "docs/a.md", &read, &["docs/a.md"]);
        assert_eq!(causes.len(), 1, "{findings:?}");
    }
    assert_eq!(
        failure(exited(1, &report(error, 1))),
        Failure::Unreadable,
        "it exits 1 and does not block"
    );
    assert_eq!(failure(exited(0, &with(""))), Failure::Unreadable);
    let unsaid = report("", 1).replace("\"blocking\":false,", "");
    assert_eq!(failure(exited(0, &unsaid)), Failure::Unreadable);
}

#[test]
fn rfc_13_s5_a_quiet_or_unknown_run_at_exit_0_keeps_the_findings_it_read() {
    let check = urzua("[\"docs/**\"]");
    let error = r#"{"rule":"e","severity":"error","file":"docs/a.md","message":"m"}"#;
    let decider =
        r#"{"rule":"diff.decider-required","severity":"info","file":"docs/a.md","message":"d"}"#;
    let unknown = r#"{"rule":"r","severity":"fatal","file":"docs/a.md","message":"m"}"#;
    for (text, expected) in [
        (report(&format!("{error},{decider}"), 0), Failure::Quiet),
        (
            report(&format!("{error},{unknown},{decider}"), 1),
            Failure::Unknown,
        ),
        (
            report(&format!("{unknown},{error},{decider}"), 1),
            Failure::Unknown,
        ),
    ] {
        let read = read_run(&check, 1, exited(0, &text));
        let warning = reported(&read);
        assert_eq!(
            (warning.failure, warning.severity),
            (expected, Severity::Warning)
        );
        let rules: Vec<String> = causes_of(&check, "docs/a.md", &read, &["docs/a.md"])
            .into_iter()
            .map(|c| c.rule)
            .collect();
        assert_eq!(rules, ["urzua/e", "urzua/diff.decider-required"], "{text}");
        let entry = entry(&check, &["docs/a.md".into()], &[read], Duration::ZERO);
        assert_eq!(entry.status, CheckStatus::Fail);
    }
    let read = read_run(&check, 1, exited(0, &report("", 0)));
    let entry = entry(&check, &["docs/a.md".into()], &[read], Duration::ZERO);
    assert_eq!(entry.status, CheckStatus::NotRun);
}

#[test]
fn a_runner_that_failed_before_the_tool_answered_names_its_reason() {
    for f in [Failure::Unreadable, Failure::Unknown, Failure::NotRun] {
        let read = read_run(&urzua("[\"docs/**\"]"), 1, Raw::Failed(f, "why".into()));
        let failed = read.unwrap_err();
        assert_eq!((failed.failure, failed.severity), (f, Severity::Warning));
        assert!(failed.message.contains("why"), "{}", failed.message);
    }
}

#[test]
fn ascii_case_a_glob_owns_a_path_spelled_in_another_case() {
    let check = urzua("[\"docs/adr/**\"]");
    assert!(check.owns("docs/adr/ADR-1.md"));
    assert!(check.owns("docs/ADR/ADR-1.md"));
    assert!(check.owns("DOCS/adr/x.md"));
    assert!(!check.owns("docs/guide.md"));
}

#[test]
fn folding_widens_what_a_check_owns_but_never_what_it_excludes() {
    let c = config(
        "  records:\n    native: urzua\n    globs: [\"docs/adr/**\"]\n    exclude: [\"docs/adr/README.md\"]\n",
    );
    let check = session_checks(&c).remove(0);
    assert!(!check.owns("docs/adr/README.md"));
    assert!(
        check.owns("docs/adr/readme.md"),
        "a different file on a case-sensitive file system"
    );
}

#[test]
fn unicode_case_and_hfs_ignored_code_points_fold_into_a_checks_globs() {
    let check = urzua("[\"docs/adr/**\"]");
    assert!(check.owns("doc\u{17f}/adr/ADR-1.md"), "long s");
    assert!(check.owns("docs/adr/\u{212a}.md"));
    assert!(
        check.owns("docs/a\u{200c}dr/ADR-1.md"),
        "zero-width non-joiner"
    );
    assert!(matches_folded(".urzua/**", ".urz\u{200c}ua/config.yaml"));
    assert!(matches_folded(".urzua/**", ".URZUA/config.yaml"));
    assert!(!matches_folded(".urzua/**", ".urzuax/config.yaml"));
}

#[test]
fn a_unicode_fold_that_changes_the_length_never_loses_an_ascii_case_match() {
    let check = urzua("[\"docs/adr/?.md\"]");
    assert!(check.owns("docs/ADR/\u{df}.md"));
    assert!(matches_folded("A?", "a\u{130}"));
}

#[test]
fn rfc_13_s2_urzua_examining_nothing_is_quiet_even_without_globs() {
    let c = config("  records:\n    native: urzua\n");
    let check = session_checks(&c).remove(0);
    assert_eq!(
        reported(&read_run(&check, 1, exited(0, &report("", 0)))).failure,
        Failure::Quiet
    );
}

#[test]
fn rfc_13_s4_a_decider_finding_is_refused_whatever_its_severity_or_floor() {
    let c = config(
        "  records:\n    native: urzua\n    globs: [\"docs/**\"]\n    min_severity: error\n",
    );
    let check = session_checks(&c).remove(0);
    let needs = format!(
        r#"{{"rule":"diff.decider-required","severity":"info","file":"docs/a.md","message":"ADR-4 needs deciders","needs":{{"group":"deciders","logins":["alice"],"resolved_at":"{COMMIT}"}}}}"#
    );
    let flat = r#"{"rule":"diff.decider-required","severity":"warning","file":"docs/a.md","message":"ADR-4 needs deciders"}"#;
    let info = r#"{"rule":"style","severity":"info","file":"docs/a.md","message":"m"}"#;
    for finding in [needs.as_str(), flat] {
        let read = read_run(
            &check,
            1,
            exited(0, &report(&format!("{finding},{info}"), 1)),
        );
        assert_eq!(
            read.as_ref().unwrap().suppressed.get(&Severity::Info),
            Some(&1)
        );
        let causes = causes_of(&check, "docs/a.md", &read, &["docs/a.md"]);
        assert_eq!(causes.len(), 1, "{finding}");
        assert_eq!(causes[0].rule, "urzua/diff.decider-required");
        assert_eq!(causes[0].path.as_deref(), Some("docs/a.md"));
    }
}

#[test]
fn rfc_13_s1_warnings_decide_nothing_and_a_finding_outside_the_call_counts_against_every_path() {
    let check = urzua("[\"docs/**\"]");
    let warning = r#"{"rule":"w","severity":"warning","file":"docs/a.md","message":"m"}"#;
    let read = read_run(&check, 1, exited(0, &report(warning, 1)));
    assert!(causes_of(&check, "docs/a.md", &read, &["docs/a.md"]).is_empty());
    let elsewhere = r#"{"rule":"e","severity":"error","file":"docs/other.md","message":"m"}"#;
    let blocks = report(elsewhere, 1).replace("\"blocking\":false", "\"blocking\":true");
    let read = read_run(&check, 1, exited(1, &blocks));
    let causes = causes_of(&check, "docs/a.md", &read, &["docs/a.md"]);
    assert_eq!(causes[0].path, None);
    assert_eq!(causes[0].rule, "urzua/e");
}

fn policy(path: &str) -> PathAnswer {
    let facts = Facts {
        canonical: true,
        git_dir: false,
    };
    answer(path, facts, Judged::NoPolicy)
}

#[test]
fn rfc_13_s1_the_verdict_is_the_strictest_of_every_source_and_names_every_reason() {
    let base: ObjectId = COMMIT.parse().unwrap();
    let asked = |path: &str| Asked {
        sha256: "0".repeat(64),
        policy: policy(path),
    };
    let (allow, paths) = decide(&base, None, &[asked("a"), asked("b")], Vec::new());
    assert_eq!(allow.kind, Kind::Allow);
    assert!(allow.well_formed());
    assert!(paths.iter().all(|p| p.verdict == Kind::Allow));
    let causes = vec![
        cause("urzua/x", Some("a"), "m".into()),
        cause("garita/check-timeout", Some("a"), "t".into()),
    ];
    let (refuse, paths) = decide(&base, None, &[asked("a"), asked("b")], causes);
    assert_eq!(refuse.kind, Kind::Refuse);
    assert!(refuse.well_formed());
    assert_eq!(refuse.reasons.len(), 2);
    assert_eq!(
        paths.iter().map(|p| p.verdict).collect::<Vec<_>>(),
        [Kind::Refuse, Kind::Allow]
    );
    assert_eq!(refuse.bound.len(), 2);
}

#[test]
fn rfc_13_s2_the_session_checks_are_the_target_refs_marked_checks() {
    let c = config(
        "  records:\n    native: urzua\n    globs: [\"docs/**\"]\n    exclude: [\"docs/x/**\"]\n    min_severity: error\n    session: { timeout: 2s }\n  off:\n    native: urzua\n    session: false\n  other:\n    run: x\n",
    );
    let checks = session_checks(&c);
    assert_eq!(checks.len(), 1);
    let check = &checks[0];
    assert_eq!(check.name, "records");
    assert_eq!(check.globs.as_deref(), Some(&["docs/**".to_string()][..]));
    assert!(check.owns("docs/a.md") && !check.owns("docs/x/a.md") && !check.owns("src/a.rs"));
    assert_eq!(
        (check.min_severity, check.timeout),
        (Severity::Error, Duration::from_secs(2))
    );
    assert_eq!(check.source(), "urzua");
}

#[test]
fn rfc_13_s1_paths_rows_1_to_3_refuse_are_given_to_no_check() {
    let check = urzua("[\"**\"]");
    let mut refused = policy("docs/a.md");
    refused.reason = Reason::NotCanonical;
    refused.kind = Kind::Refuse;
    let mut protected = policy("docs/b.md");
    protected.reason = Reason::NeedsPerson;
    protected.kind = Kind::Refuse;
    let routes = route(&[check], &[refused, protected, policy("docs/c.md")]);
    assert_eq!(routes, [vec!["docs/b.md".to_string(), "docs/c.md".into()]]);
    let _ = PathSource::NoPolicy;
}

/// urzua's documented `status.decider-group-needed` example (urzua docs/reference/check.md).
fn decider_group(detail: &str) -> String {
    format!(
        r#"{{"rule":"status.decider-group-needed","severity":"info","file":"docs/adr/ADR-0007-use-queue.md","line":null,"message":"docs/adr/ADR-0007-use-queue.md: Status moved from 'Proposed' to 'Accepted'","detail":{{{detail}}}}}"#
    )
}

const GROUP_DETAIL: &str = r#""record":"ADR-7","field":"Status","from":"Proposed","to":"Accepted","gate":"type adr to Accepted, Rejected","group":"maintainers","logins":["alice","bob"],"authority_rev":"3f1c0d2e9b7a4c5d6e8f0a1b2c3d4e5f60718293""#;

fn group_causes(detail: &str) -> Vec<Cause> {
    let c = config(
        "  records:\n    native: urzua\n    globs: [\"docs/**\"]\n    min_severity: error\n",
    );
    let check = session_checks(&c).remove(0);
    let path = "docs/adr/ADR-0007-use-queue.md";
    let read = read_run(&check, 1, exited(0, &report(&decider_group(detail), 1)));
    assert!(clean(&read), "{read:?}");
    causes_of(&check, path, &read, &[path])
}

#[test]
fn mile_14_urzuas_decider_group_finding_is_refused_naming_its_group_and_logins() {
    let causes = group_causes(GROUP_DETAIL);
    assert_eq!(causes.len(), 1, "{causes:?}");
    assert_eq!(causes[0].rule, "urzua/status.decider-group-needed");
    assert_eq!(
        causes[0].path.as_deref(),
        Some("docs/adr/ADR-0007-use-queue.md")
    );
    assert!(
        causes[0].message.contains("`maintainers` (alice, bob)"),
        "{}",
        causes[0].message
    );
    let new_record = GROUP_DETAIL.replace(r#""from":"Proposed","#, "");
    assert_eq!(group_causes(&new_record).len(), 1);
}

#[test]
fn mile_14_a_decider_group_finding_with_no_one_or_no_group_is_still_refused() {
    for (detail, says) in [
        (
            GROUP_DETAIL.replace(r#""logins":["alice","bob"],"#, ""),
            "`maintainers`, which lists no one, so there is no one to ask",
        ),
        (
            GROUP_DETAIL.replace(r#"["alice","bob"]"#, "[]"),
            "`maintainers`, which lists no one, so there is no one to ask",
        ),
        (
            GROUP_DETAIL.replace(r#""group":"maintainers","#, ""),
            "a decider group garita could not read, so there is no one to ask",
        ),
        (String::new(), "a decider group garita could not read"),
    ] {
        let causes = group_causes(&detail);
        assert_eq!(causes.len(), 1, "{detail}");
        assert_eq!(causes[0].rule, "urzua/status.decider-group-needed");
        assert!(causes[0].message.contains(says), "{}", causes[0].message);
    }
}

#[test]
fn mile_14_urzuas_version_is_compared_as_a_semantic_version() {
    assert_eq!(semver("0.4.28"), Some((0, 4, 28)));
    assert!(reports_decider_group(Some("0.4.28")));
    assert!(reports_decider_group(Some("0.4.100")));
    assert!(reports_decider_group(Some("0.5.0")));
    assert!(reports_decider_group(Some("1.0.0")));
    for below in [
        "0.4.27",
        "0.4.3",
        "0.3.99",
        "0.4.28-rc.1",
        "v0.4.28",
        "0.4",
        "0.4.28.1",
        "0.4.x",
        "",
        " 0.4.28",
        "0.4.+28",
    ] {
        assert!(!reports_decider_group(Some(below)), "{below}");
    }
    assert!(!reports_decider_group(None));
}

#[test]
fn mile_14_only_an_urzua_at_the_decider_finding_version_judges_records() {
    let run = |check: &SessionCheck, version: Option<&str>| {
        let raw = Raw::Exited {
            code: 0,
            stdout: report("", 1),
            version: version.map(String::from),
        };
        read_run(check, 1, raw).unwrap().judges_records
    };
    let check = urzua("[\"docs/**\"]");
    assert!(run(&check, Some("0.4.28")));
    assert!(!run(&check, Some("0.4.27")));
    assert!(!run(&check, Some("garbage")));
    assert!(!run(&check, None));
    let other = SessionCheck {
        form: CheckForm::Native {
            tool: "other".into(),
        },
        ..check
    };
    assert!(!run(&other, Some("0.4.28")));
}

fn judged(code: i32, stdout: &str) -> Raw {
    Raw::Judged {
        code,
        stdout: stdout.to_string(),
        version: Some("0.4.28".to_string()),
    }
}

/// An `urzua judge` report: its `kind`, the entries under `reasons` or `why`, and its findings.
fn judge_report(kind: &str, entries: &str, findings: &str) -> String {
    let (reasons, why) = match kind {
        "ask" => ("", entries),
        _ => (entries, ""),
    };
    format!(
        r#"{{"status":"ok","blocking":{},"findings":[{findings}],"examined":{{"paths":2,"records":2}},"notices":[],
        "verdict":{{"schema":1,"kind":"{kind}","bound":[],"base":"{COMMIT}","person":null,"whom":[{{"group":"x","source":"urzua"}}],"why":[{why}],"reasons":[{reasons}]}},
        "harness_verdict":{{"verdict":"allow","path":"p","message":"","findings":[]}},"schema_version":1,
        "next_action":null,"next_action_reason":null,"next_action_inputs":[]}}"#,
        kind != "allow"
    )
}

const ACCEPTANCE: &str = r#"{"rule":"harness.acceptance","path":"docs/adr/ADR-1.md","message":"refused: a decider move"}"#;

const ASKED: &[&str] = &["docs/adr/ADR-1.md", "docs/adr/ADR-2.md"];

const DECIDER_ON_1: &str = r#"{"rule":"status.decider-group-needed","severity":"info","file":"docs/adr/ADR-1.md","message":"moved","needs":{"group":"maintainers","logins":["alice"],"resolved_at":"5d41402abc4b2a76b9719d911017c592a3f0b2c1"}}"#;

fn judged_causes(code: i32, stdout: &str) -> (RunRead, Vec<(String, Option<String>)>) {
    let check = urzua("[\"docs/**\"]");
    let read = read_run(&check, 2, judged(code, stdout));
    let causes = causes_of(&check, "docs/adr/ADR-1.md", &read, ASKED)
        .into_iter()
        .map(|c| (c.rule, c.path))
        .collect();
    (read, causes)
}

fn at(rule: &str) -> (String, Option<String>) {
    (rule.to_string(), Some("docs/adr/ADR-1.md".to_string()))
}

#[test]
fn mile_15_allow_with_exit_0_allows_unless_a_finding_refuses() {
    let (read, causes) = judged_causes(0, &judge_report("allow", "", ""));
    assert!(clean(&read), "{read:?}");
    assert!(causes.is_empty());
    assert!(read.unwrap().judges_records);
    let (read, causes) = judged_causes(0, &judge_report("allow", "", DECIDER_ON_1));
    assert!(clean(&read), "{read:?}");
    assert_eq!(causes, [at("urzua/status.decider-group-needed")]);
}

#[test]
fn mile_15_refuse_with_exit_1_passes_each_reason_through_under_urzua() {
    let reasons = format!(
        r#"{ACCEPTANCE},{{"rule":"harness.protected-paths","path":"docs/adr/ADR-2.md","message":"protected"}}"#
    );
    let check = urzua("[\"docs/**\"]");
    let read = read_run(&check, 2, judged(1, &judge_report("refuse", &reasons, "")));
    assert!(clean(&read), "{read:?}");
    let causes = causes_of(&check, "docs/adr/ADR-1.md", &read, ASKED);
    let got: Vec<(&str, Option<&str>, &str)> = causes
        .iter()
        .map(|c| (c.rule.as_str(), c.path.as_deref(), c.message.as_str()))
        .collect();
    assert_eq!(
        got,
        [
            (
                "urzua/harness.acceptance",
                Some("docs/adr/ADR-1.md"),
                "refused: a decider move"
            ),
            (
                "urzua/harness.protected-paths",
                Some("docs/adr/ADR-2.md"),
                "protected"
            ),
        ]
    );
}

#[test]
fn mile_15_ask_with_exit_1_refuses_in_phase_1_naming_each_why() {
    let why =
        r#"{"path":"docs/adr/ADR-1.md","check":"records","rule":"status.decider-group-needed"}"#;
    let (read, causes) = judged_causes(1, &judge_report("ask", why, ""));
    assert!(clean(&read), "{read:?}");
    assert_eq!(causes, [at("urzua/status.decider-group-needed")]);
}

#[test]
fn mile_15_a_reason_the_same_as_a_findings_cause_is_given_once() {
    let reasons = format!(
        r#"{ACCEPTANCE},{{"rule":"status.decider-group-needed","path":"docs/adr/ADR-1.md","message":"needs maintainers"}}"#
    );
    let (_, causes) = judged_causes(1, &judge_report("refuse", &reasons, DECIDER_ON_1));
    assert_eq!(
        causes,
        [
            at("urzua/status.decider-group-needed"),
            at("urzua/harness.acceptance")
        ]
    );
}

#[test]
fn mile_15_a_kind_that_disagrees_with_the_exit_code_decides_by_the_stricter() {
    let (read, causes) = judged_causes(0, &judge_report("refuse", ACCEPTANCE, ""));
    assert!(clean(&read), "{read:?}");
    assert_eq!(causes, [at("urzua/harness.acceptance")]);
    let why = r#"{"path":"docs/adr/ADR-1.md","rule":"status.decider-group-needed"}"#;
    let (_, causes) = judged_causes(0, &judge_report("ask", why, ""));
    assert_eq!(causes, [at("urzua/status.decider-group-needed")]);
    for stdout in [judge_report("allow", "", ""), "oops".to_string()] {
        let (read, causes) = judged_causes(1, &stdout);
        let failed = reported(&read);
        assert_eq!(
            (failed.failure, failed.severity),
            (Failure::Unreadable, Severity::Error),
            "{stdout}"
        );
        assert_eq!(causes, [at("garita/check-unreadable")]);
    }
}

#[test]
fn mile_15_a_refusal_with_no_reason_garita_can_read_still_refuses() {
    for (kind, entries) in [
        ("refuse", ""),
        ("refuse", r#"{"path":"docs/adr/ADR-1.md"}"#),
        ("ask", ""),
    ] {
        let (read, causes) = judged_causes(1, &judge_report(kind, entries, ""));
        assert_eq!(
            reported(&read).severity,
            Severity::Error,
            "{kind} {entries}"
        );
        assert_eq!(causes, [at("garita/check-unreadable")], "{kind} {entries}");
    }
}

#[test]
fn mile_15_exit_2_unreadable_and_unknown_after_exit_0_are_warnings() {
    let contract = judge_report("allow", "", "").replace(
        r#""schema_version":1"#,
        r#""schema_version":1,"tool":{"contract_version":"2.0"}"#,
    );
    let cases = [
        (2, judge_report("allow", "", ""), Failure::NotRun),
        (0, "oops".to_string(), Failure::Unreadable),
        (0, r#"{"status":"ok"}"#.to_string(), Failure::Unreadable),
        (0, judge_report("maybe", "", ""), Failure::Unknown),
        (0, contract, Failure::Unknown),
    ];
    for (code, stdout, failure) in cases {
        let (read, causes) = judged_causes(code, &stdout);
        let failed = reported(&read);
        assert_eq!(
            (failed.failure, failed.severity),
            (failure, Severity::Warning),
            "{stdout}"
        );
        assert!(causes.is_empty(), "{stdout}: {causes:?}");
    }
}

#[test]
fn mile_15_an_unknown_kind_after_exit_1_refuses() {
    let (read, causes) = judged_causes(1, &judge_report("maybe", "", ""));
    let failed = reported(&read);
    assert_eq!(
        (failed.failure, failed.severity),
        (Failure::Unknown, Severity::Error)
    );
    assert_eq!(causes, [at("garita/check-unknown")]);
}

#[test]
fn mile_15_whom_and_why_are_never_taken_from_urzua() {
    let why = r#"{"path":"docs/adr/ADR-1.md","rule":"status.decider-group-needed"}"#;
    let check = urzua("[\"docs/**\"]");
    let read = read_run(&check, 2, judged(1, &judge_report("ask", why, "")));
    let causes = causes_of(&check, "docs/adr/ADR-1.md", &read, ASKED);
    let base: ObjectId = COMMIT.parse().unwrap();
    let (verdict, _) = decide(&base, None, &[], causes);
    assert_eq!(verdict.kind, Kind::Refuse);
    assert!(verdict.whom.is_empty() && verdict.why.is_empty());
}

#[test]
fn mile_15_urzua_judge_runs_from_0_4_28_when_describe_lists_judge() {
    let describe = |version: &str, judge: bool| {
        let judge = if judge {
            r#",{"name":"judge","profile":"gate","scopes":[],"stdin":{"format":"json"}}"#
        } else {
            ""
        };
        crate::native::read_describe(&format!(
            r#"{{"name":"urzua","version":"{version}","contract_version":"1.0","commands":[
            {{"name":"check","profile":"gate","scopes":["paths"]}}{judge}]}}"#
        ))
        .unwrap()
    };
    assert!(runs_urzua_judge(&describe("0.4.28", true)));
    assert!(runs_urzua_judge(&describe("0.5.0", true)));
    assert!(!runs_urzua_judge(&describe("0.4.27", true)));
    assert!(!runs_urzua_judge(&describe("0.4.28", false)));
    assert!(!runs_urzua_judge(&describe("0.4.28-rc.1", true)));
    assert_eq!(describe("0.4.28", true).gate().unwrap().name, "check");
}

#[test]
fn mile_15_the_query_names_the_base_commit_no_person_and_base64_content() {
    let query = judge_query(
        COMMIT,
        &[("docs/a.md", &b"ab"[..]), ("docs/b.md", &b"\x00\xff"[..])],
    );
    let value: Value = serde_json::from_str(&query).unwrap();
    assert_eq!(
        value,
        serde_json::json!({
            "schema": 1, "query": "judge", "base": COMMIT, "person": null,
            "paths": [
                {"path": "docs/a.md", "content": "YWI="},
                {"path": "docs/b.md", "content": "AP8="},
            ],
        })
    );
}
