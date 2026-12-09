use std::collections::BTreeSet;
use std::fs;
use std::path::PathBuf;

use garita_core::ObjectId;
use garita_core::config::Config;
use garita_core::describe::{CONTRACT_VERSION, describe};
use garita_core::judge::{Asked, JudgeAnswer, decide, into_report};
use garita_core::policy::{
    Facts, Judged, PathAnswer, PathSource, PolicyAnswer, PolicyMatch, SOURCE, answer,
};
use garita_core::query::{self, QueryKind};
use garita_core::receipt::{RECEIPT_VERSION, Receipt, ReceiptCheck, ResultWord, Tool};
use garita_core::report::{
    CheckEntry, CheckKind, CheckStatus, Finding, Report, RequiredCheck, Risk, RiskSource,
    RunContext, RunError, Scope, ScopeKind, Severity, StageEntry, StageStatus, Trigger,
};
use garita_core::risk::{Escalated, Touched};
use garita_core::verdict::{Cause, Kind, Needs, Whom};
use garita_core::weakening::{Change, examine, unavailable};

const COMMIT: &str = "1b29de5ea3f04c7d9a6b2e8f5c1d0a7b3e9f4c62";
const TREE: &str = "9c1e4f2ab07d5e3c8f1a6b4d2e0c9f7a5b3d1e80";
const WORKTREE: &str = "4e7a1c9b2d5f8036a1b4c7e0d3f6a9c2b5e8d1f4";
const RUN_ID: &str = "01M7XM3Q4T8Z6R2K9V5B1N0HCW";
const STARTED: &str = "2026-11-21T03:15:02Z";
const FINISHED: &str = "2026-11-21T03:15:04Z";
const RECEIPT_PATH: &str = ".garita/receipts/20261121T031502Z-push-01M7XM3Q4T8Z6R2K9V5B1N0HCW.json";

fn scope() -> Scope {
    Scope {
        kind: ScopeKind::Affected,
        files: Some(vec!["src/app.ts".into(), "src/util.ts".into()]),
        packages: Some(vec!["frontend".into()]),
    }
}

fn context(receipt: bool) -> RunContext {
    RunContext {
        trigger: Some(Trigger::Push),
        commit: Some(COMMIT.into()),
        tree: Some(TREE.into()),
        scope: Some(scope()),
        receipt: receipt.then(|| RECEIPT_PATH.into()),
        ..RunContext::default()
    }
}

fn entry(name: &str, kind: CheckKind, status: CheckStatus, files: u64) -> CheckEntry {
    CheckEntry {
        duration_ms: 412,
        examined: [("files".to_string(), files)].into(),
        rerun: Some(format!("garita run {name}")),
        output: Some(format!(".garita/receipts/{RUN_ID}/{name}.log")),
        ..CheckEntry::new(name, kind, status)
    }
}

fn finding(check: &str, severity: Severity, file: Option<&str>, line: Option<u64>) -> Finding {
    Finding {
        check: Some(check.into()),
        severity,
        rule: format!("{check}/rule"),
        file: file.map(Into::into),
        line: line.and_then(std::num::NonZeroU64::new),
        column: line.and_then(|_| std::num::NonZeroU64::new(5)),
        message: "Unexpected `debugger` statement".into(),
        fix: None,
        fix_argv: None,
        repro_argv: None,
        fingerprint: Some("5d1c0e9a".into()),
        needs: None,
    }
}

fn pass_report() -> Report {
    let checks = vec![
        entry("lint", CheckKind::Lint, CheckStatus::Pass, 38),
        entry("format", CheckKind::Format, CheckStatus::Pass, 38),
    ];
    Report::from_run(context(true), checks, Vec::new(), None)
}

fn warn_report() -> Report {
    let checks = vec![
        entry("lint", CheckKind::Lint, CheckStatus::Warn, 38),
        entry("format", CheckKind::Format, CheckStatus::Pass, 38),
    ];
    let findings = vec![finding(
        "lint",
        Severity::Warning,
        Some("src/app.ts"),
        Some(12),
    )];
    Report::from_run(context(true), checks, findings, None)
}

fn fail_report() -> Report {
    let checks = vec![
        entry("lint", CheckKind::Lint, CheckStatus::Fail, 38),
        entry("types", CheckKind::Types, CheckStatus::Pass, 38),
    ];
    let findings = vec![
        finding("lint", Severity::Error, Some("src/app.ts"), Some(1302)),
        finding("lint", Severity::Error, Some("src/util.ts"), Some(7)),
    ];
    Report::from_run(context(true), checks, findings, None)
}

const RISK_POLICY: &str = r#"
schema_version: 1
risk:
  classes:
    - { name: routine, approvals: 0 }
    - { name: core }
    - { name: guarded, author_counts: false }
  default: core
  match:
    - { paths: ["docs/**"], class: routine }
    - { paths: ["src/**"], class: guarded }
"#;

fn required(report: &Report) -> Vec<RequiredCheck> {
    report
        .checks
        .iter()
        .map(|c| RequiredCheck {
            check: c.name.clone(),
            system: 0,
            status: Some(c.status),
            met_by: None,
        })
        .collect()
}

/// The pass report with the class its files match.
fn risk_matched_report() -> Report {
    let policy = Config::parse(RISK_POLICY).unwrap().risk.unwrap();
    let touched = [
        Touched::path("src/app.ts"),
        Touched::renamed("src/util.ts", "lib/util.ts"),
        Touched::path("docs/a.md"),
    ];
    let mut report = pass_report();
    let risk = policy.report(policy.match_change(&touched));
    report.risk = Some(Some(risk.with_required(required(&report))));
    report
}

/// The pass report of a change to a spec under `docs/`, which a built-in pattern protects.
fn risk_protected_builtin_report() -> Report {
    let policy = Config::parse(RISK_POLICY).unwrap().risk.unwrap();
    let touched = [
        Touched::path("docs/model/Gate.TLA"),
        Touched::path("docs/a.md"),
    ];
    let mut report = pass_report();
    report.scope = Some(Scope {
        files: Some(touched.iter().map(|t| t.path.clone()).collect()),
        ..scope()
    });
    let risk = policy.report(policy.match_change(&touched));
    report.risk = Some(Some(risk.with_required(required(&report))));
    report
}

const ESCALATE_POLICY: &str = r#"
schema_version: 1
risk:
  classes:
    - { name: routine, approvals: 0 }
    - { name: standard, approvals: 0 }
    - { name: guarded, approvals: 1 }
  default: standard
  match:
    - { paths: ["docs/**"], class: routine }
    - { paths: ["src/**", "tests/**"], class: standard }
  escalate:
    - { rule: test-weakening, class: guarded, tests: ["tests/**"] }
"#;

/// The pass report of a change that removes an assertion, which the escalation sends to a person.
fn risk_escalated_report() -> Report {
    let policy = Config::parse(ESCALATE_POLICY).unwrap().risk.unwrap();
    let path = "tests/engine/risk.rs";
    let patch = format!(
        "diff --git a/{path} b/{path}\nindex 1111111..2222222 100644\n--- a/{path}\n+++ b/{path}\n@@ -88 +87,0 @@\n-    assert_eq!(risk.class, Some(\"core\"));\n"
    );
    let found: Vec<Escalated> = examine(&policy.escalate[0].settings, path, Change::Patch(&patch))
        .into_iter()
        .map(|weakening| Escalated {
            entry: 0,
            weakening,
        })
        .collect();
    let findings = found.iter().map(|f| f.weakening.finding()).collect();
    let mut report = Report::from_run(context(true), pass_report().checks, findings, None);
    let matched = policy.match_change(&[Touched::path("src/app.ts"), Touched::path(path)]);
    let risk = policy.report(policy.escalate(matched, &found));
    report.risk = Some(Some(risk.with_required(required(&report))));
    report
}

/// The pass report of a change whose escalation pass could not run, which names no file.
fn risk_escalated_unavailable_report() -> Report {
    let policy = Config::parse(ESCALATE_POLICY).unwrap().risk.unwrap();
    let found = [Escalated {
        entry: 0,
        weakening: unavailable("it ran past its timeout of 30.000s"),
    }];
    let findings = found.iter().map(|f| f.weakening.finding()).collect();
    let mut report = Report::from_run(context(true), pass_report().checks, findings, None);
    let matched = policy.match_change(&[Touched::path("tests/a.rs")]);
    let risk = policy.report(policy.escalate(matched, &found));
    report.risk = Some(Some(risk.with_required(required(&report))));
    report
}

/// What `garita risk` prints: the class, and the checks the `ci` trigger would run.
fn risk_read_report() -> Report {
    let policy = Config::parse(RISK_POLICY).unwrap().risk.unwrap();
    let context = RunContext {
        commit: Some(COMMIT.into()),
        tree: Some(TREE.into()),
        ..RunContext::default()
    };
    let mut report = Report::from_run(context, Vec::new(), Vec::new(), None);
    let required = ["lint", "types"]
        .into_iter()
        .map(|check| RequiredCheck {
            check: check.into(),
            system: 0,
            status: None,
            met_by: None,
        })
        .collect();
    let risk = policy.report(policy.match_change(&[Touched::path("docs/a.md")]));
    report.risk = Some(Some(risk.with_required(required)));
    report
}

const CANONICAL: Facts = Facts {
    canonical: true,
    git_dir: false,
};

/// The answer for `path` under `RISK_POLICY`, with nothing on disk refusing it.
fn policy_judged(path: &str) -> Judged {
    let policy = Config::parse(RISK_POLICY).unwrap().risk.unwrap();
    let risk = policy.report(policy.match_change(&[Touched::path(path)]));
    Judged::Class {
        class: risk.class.unwrap(),
        source: match risk.source {
            RiskSource::Default => PathSource::Default,
            _ => PathSource::Matched,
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

fn policy_answers(paths: Vec<PathAnswer>, person: Option<&str>) -> Report {
    PolicyAnswer::new(
        COMMIT.into(),
        person.map(String::from),
        Some(TREE.into()),
        paths,
    )
    .into_report(Vec::new())
}

/// What `garita policy` prints: one answer per path asked, blocking since one is refused.
fn policy_report() -> Report {
    let paths = vec![
        answer("src/app.ts", CANONICAL, policy_judged("src/app.ts")),
        answer("docs/a.md", CANONICAL, policy_judged("docs/a.md")),
        answer(
            ".git/hooks/pre-commit",
            Facts {
                git_dir: true,
                ..CANONICAL
            },
            policy_judged(".git/hooks/pre-commit"),
        ),
    ];
    policy_answers(paths, None)
}

fn policy_all_allow_report() -> Report {
    let paths = ["docs/a.md", "docs/b.md"]
        .map(|p| answer(p, CANONICAL, policy_judged(p)))
        .to_vec();
    policy_answers(paths, Some("alice"))
}

/// The `ask` entry RFC-7 §4 defines, which garita does not give until `session: ask` is honoured.
fn policy_ask_report() -> Report {
    let ask = PathAnswer {
        kind: Kind::Ask,
        whom: Some(vec![Whom {
            group: None,
            source: SOURCE.into(),
        }]),
        ..answer("src/app.ts", CANONICAL, policy_judged("src/app.ts"))
    };
    let allow = answer("docs/a.md", CANONICAL, policy_judged("docs/a.md"));
    policy_answers(vec![ask, allow], Some("alice"))
}

fn policy_not_run_report() -> Report {
    Report::not_run(
        RunContext::default(),
        query::parse("{}").expect_err("an empty object is no query"),
    )
}

/// What `garita judge` prints for `paths`, each with its content and RFC-12's answer, and `causes`.
fn judge_report(paths: &[(&str, &[u8])], causes: Vec<Cause>, findings: Vec<Finding>) -> Report {
    let base: ObjectId = COMMIT.parse().unwrap();
    let asked: Vec<Asked> = paths
        .iter()
        .map(|(p, content)| Asked {
            sha256: sha256_of(content),
            policy: answer(p, CANONICAL, policy_judged(p)),
        })
        .collect();
    let (verdict, judged) = decide(&base, None, &asked, causes);
    let detail = JudgeAnswer {
        tip: COMMIT.into(),
        merge_base: Some(TREE.into()),
        paths: judged,
    };
    let mut entry = CheckEntry::new("records", CheckKind::Records, CheckStatus::NotRun);
    entry.duration_ms = 3000;
    entry.examined = [("paths".to_string(), 1)].into();
    into_report(verdict, detail, vec![entry], findings)
}

const NEW_SHA: &str = "7aa7a5359173d05b63cfd682e3c38487f3cb4f7f1d60659fe59fab1505977d4c";
const X_SHA: &str = "2d711642b726b04401627ca9fbac32f5c8530fb1903cc4db02258717921a4881";

/// The sha256 of each content a golden uses, so garita-core needs no hasher.
fn sha256_of(content: &[u8]) -> String {
    match content {
        b"new\n" => NEW_SHA.into(),
        _ => X_SHA.into(),
    }
}

fn judge_allow_report() -> Report {
    let mut report = judge_report(&[("docs/a.md", b"new\n")], Vec::new(), Vec::new());
    report.checks.clear();
    report
}

fn judge_refuse_report() -> Report {
    let decider = Finding {
        check: Some("records".into()),
        severity: Severity::Warning,
        rule: "urzua/diff.decider-required".into(),
        file: Some("docs/adr/ADR-4-x.md".into()),
        line: None,
        column: None,
        message: "ADR-4 Status Draft to Accepted needs deciders".into(),
        fix: None,
        fix_argv: None,
        repro_argv: None,
        fingerprint: None,
        needs: Some(Box::new(Needs {
            group: "deciders".into(),
            logins: vec!["alice".into()],
            resolved_at: COMMIT.into(),
        })),
    };
    let causes = vec![
        Cause {
            rule: "garita/record-in-session".into(),
            path: Some("docs/adr/ADR-4-x.md".into()),
            message: "docs/adr/ADR-4-x.md is a record records judges, and until urzua reports the decider a change needs and reads its configuration at a commit, a record is not written in session".into(),
        },
        Cause {
            rule: "urzua/diff.decider-required".into(),
            path: Some("docs/adr/ADR-4-x.md".into()),
            message: "ADR-4 Status Draft to Accepted needs deciders; it needs a person in urzua's group `deciders`, and in this version that is refused".into(),
        },
        Cause {
            rule: "garita/check-timeout".into(),
            path: Some("docs/adr/ADR-4-x.md".into()),
            message: "records did not answer within 3 s and was killed".into(),
        },
    ];
    judge_report(
        &[
            ("docs/adr/ADR-4-x.md", b"x"),
            ("docs/a.md", b"new\n"),
            ("src/app.ts", b"x"),
        ],
        causes,
        vec![decider],
    )
}

fn judge_not_run_report() -> Report {
    Report::not_run(
        RunContext::default(),
        RunError::usage("base is the target branch's tip as a full commit id, never a ref name"),
    )
}

fn risk_none_report() -> Report {
    let mut report = pass_report();
    report.risk = Some(None);
    report
}

/// The fail report of a change whose merge base's policy is invalid.
fn risk_base_unreadable_report() -> Report {
    let mut report = fail_report();
    report.findings.insert(
        0,
        Finding {
            check: None,
            rule: "risk-unreadable".into(),
            message: "the change has no risk class, so a person must approve it: .garita/config.yaml at the merge base 1b29de5ea3f0 is not a valid config: risk.default: `high` is not a class in risk.classes; the classes are `routine`, `core`".into(),
            ..finding("lint", Severity::Info, None, None)
        },
    );
    report.risk = Some(Some(
        Risk::base_unreadable().with_required(required(&report)),
    ));
    report
}

fn not_run_report() -> Report {
    let context = RunContext {
        trigger: Some(Trigger::Commit),
        ..RunContext::default()
    };
    Report::not_run(context, RunError::environment("not a git repository"))
}

fn mixed_not_run_report() -> Report {
    let mut missing = entry("types", CheckKind::Types, CheckStatus::NotRun, 0);
    missing.rerun = None;
    let checks = vec![
        entry("lint", CheckKind::Lint, CheckStatus::Fail, 38),
        missing,
    ];
    let findings = vec![finding(
        "lint",
        Severity::Error,
        Some("src/app.ts"),
        Some(3),
    )];
    Report::from_run(context(false), checks, findings, None)
}

fn about_the_run_report() -> Report {
    let checks = vec![entry("lint", CheckKind::Lint, CheckStatus::Pass, 38)];
    let findings = vec![Finding {
        check: None,
        rule: "scope-widened".into(),
        message: "no base ref was found, so the scope is every file".into(),
        ..finding("lint", Severity::Info, None, None)
    }];
    Report::from_run(context(true), checks, findings, None)
}

fn no_location_report() -> Report {
    let checks = vec![entry("records", CheckKind::Records, CheckStatus::Fail, 4)];
    let findings = vec![finding("records", Severity::Error, None, None)];
    Report::from_run(context(true), checks, findings, None)
}

/// A failing exit-code check with its output on the check, and an unformatted file with a fix.
fn fail_output_report() -> Report {
    let records = CheckEntry {
        output_tail: Some("checked 3 records\nerror: 0004-x.md has no status\n".into()),
        output_notable: vec!["error: 0004-x.md has no status".into()],
        ..entry("records", CheckKind::Records, CheckStatus::Fail, 3)
    };
    let format = CheckEntry {
        output_tail: Some("src/[id]/page.tsx\n".into()),
        ..entry("format", CheckKind::Format, CheckStatus::Fail, 38)
    };
    let failed = garita_core::adapter::ToolFinding {
        severity: Severity::Error,
        rule: "exit-code/failed".into(),
        file: None,
        line: None,
        column: None,
        message: "exited with code 1".into(),
        fix: None,
    };
    let unformatted = garita_core::adapter::ToolFinding {
        rule: "oxfmt/unformatted".into(),
        file: Some("src/[id]/page.tsx".into()),
        message: "File is not formatted".into(),
        fix: Some(vec!["oxfmt".into(), "src/[id]/page.tsx".into()]),
        ..failed.clone()
    };
    let findings = vec![
        failed.into_finding("records"),
        unformatted.into_finding("format"),
    ];
    Report::from_run(context(true), vec![records, format], findings, None)
}

/// A staged run: the static stage fails, so the test stage is skipped.
fn staged_report() -> Report {
    let staged = |entry: CheckEntry, stage: &str| CheckEntry {
        stage: Some(stage.into()),
        ..entry
    };
    let test = CheckEntry {
        duration_ms: 0,
        examined: [].into(),
        ..entry("test", CheckKind::Test, CheckStatus::Skipped, 0)
    };
    let checks = vec![
        staged(
            entry("format", CheckKind::Format, CheckStatus::Pass, 38),
            "static",
        ),
        staged(
            entry("lint", CheckKind::Lint, CheckStatus::Fail, 38),
            "static",
        ),
        staged(test, "test"),
    ];
    let blocked = Finding {
        rule: "stage-blocked".into(),
        message: "not run: stage static failed (lint)".into(),
        fingerprint: None,
        ..finding("test", Severity::Info, None, None)
    };
    let findings = vec![
        finding("lint", Severity::Error, Some("src/app.ts"), Some(1302)),
        blocked,
    ];
    let mut report = Report::from_run(context(true), checks, findings, None);
    report.stages = Some(vec![
        StageEntry {
            name: "static".into(),
            status: StageStatus::Fail,
            skipped_by: None,
            duration_ms: Some(420),
            checks: vec!["format".into(), "lint".into()],
        },
        StageEntry {
            name: "test".into(),
            status: StageStatus::Skipped,
            skipped_by: Some("stage-blocked".into()),
            duration_ms: None,
            checks: vec!["test".into()],
        },
    ]);
    report.risk = Some(None);
    report
}

/// A `regenerated` check that found a hand-edited generated file (RFC-8 §4).
fn regenerated_report() -> Report {
    let generate: Vec<String> = [
        "sh",
        "-c",
        "cd rust/crates/garita-core/tests/contract && sha256sum -- *.schema.json > SHA256SUMS",
    ]
    .map(String::from)
    .to_vec();
    let file = "rust/crates/garita-core/tests/contract/SHA256SUMS";
    let checks = vec![CheckEntry {
        examined: [("files".to_string(), 1)].into(),
        rerun: Some("garita run --trigger push contract-sums".into()),
        output: Some(format!(".garita/receipts/{RUN_ID}/contract-sums.log")),
        ..CheckEntry::new("contract-sums", CheckKind::Other, CheckStatus::Fail)
    }];
    let findings = vec![Finding {
        check: Some("contract-sums".into()),
        severity: Severity::Error,
        rule: "regenerated/differs".into(),
        file: Some(file.into()),
        line: None,
        column: None,
        message: "differs from what the generator writes at 9c1e4f2: 1 line changed".into(),
        fix: Some(garita_core::argv::join(&generate)),
        fix_argv: Some(generate),
        repro_argv: Some(garita_core::report::rerun_argv(
            Some(Trigger::Push),
            &["contract-sums"],
            &[],
        )),
        fingerprint: Some(garita_core::adapter::fingerprint(
            "regenerated/differs",
            Some(file),
            "",
        )),
        needs: None,
    }];
    Report::from_run(context(true), checks, findings, None)
}

/// A `clean-tree` check that found a file a check rewrote (RFC-1 §10).
fn clean_tree_report() -> Report {
    let file = "src/app.ts";
    let rule = garita_core::clean_tree::DIRTY;
    let checks = vec![CheckEntry {
        examined: [("files".to_string(), 2)].into(),
        rerun: Some("garita run --trigger push clean".into()),
        output: Some(format!(".garita/receipts/{RUN_ID}/clean.log")),
        ..CheckEntry::new("clean", CheckKind::Other, CheckStatus::Fail)
    }];
    let findings = vec![Finding {
        check: Some("clean".into()),
        severity: Severity::Error,
        rule: rule.into(),
        file: Some(file.into()),
        line: None,
        column: None,
        message: "`src/app.ts` is modified in the working tree, so it is not the tree being judged"
            .into(),
        fix: None,
        fix_argv: None,
        repro_argv: Some(garita_core::report::rerun_argv(
            Some(Trigger::Push),
            &["clean"],
            &[],
        )),
        fingerprint: Some(garita_core::adapter::fingerprint(rule, Some(file), "")),
        needs: None,
    }];
    Report::from_run(context(true), checks, findings, None)
}

fn receipt_check(
    name: &str,
    kind: CheckKind,
    status: CheckStatus,
    code: Option<i32>,
) -> ReceiptCheck {
    ReceiptCheck {
        name: name.into(),
        kind,
        command: format!("{name} src/app.ts src/util.ts"),
        scope: scope(),
        tool_version: Some("1.2.3".into()),
        started_at: STARTED.into(),
        finished_at: FINISHED.into(),
        duration_ms: 412,
        exit_code: code,
        status,
        examined: [("files".to_string(), 38)].into(),
        output_tail: "2 errors".into(),
        output: "src/app.ts:1302:5 error\nsrc/util.ts:7:5 error\n2 errors".into(),
    }
}

fn receipt(result: ResultWord, checks: Vec<ReceiptCheck>, report: Report) -> Receipt {
    Receipt {
        receipt_version: RECEIPT_VERSION,
        run_id: RUN_ID.into(),
        started_at: STARTED.into(),
        finished_at: FINISHED.into(),
        trigger: Trigger::Push,
        commit: Some(COMMIT.parse().unwrap()),
        tree: TREE.parse().unwrap(),
        worktree: WORKTREE.parse().unwrap(),
        dirty: false,
        config_hash: "sha256:0f1e2d3c4b5a69788796a5b4c3d2e1f00f1e2d3c4b5a69788796a5b4c3d2e1f0"
            .into(),
        machine: "build-host".into(),
        tool: Tool {
            name: "garita".into(),
            version: "0.1.0".into(),
        },
        result,
        checks,
        report,
    }
}

fn json<T: serde::Serialize>(value: T) -> serde_json::Value {
    serde_json::to_value(value).unwrap()
}

fn cases() -> Vec<(&'static str, serde_json::Value)> {
    let fail = fail_report();
    let fail_receipt = receipt(
        ResultWord::from(fail.status),
        vec![
            receipt_check("lint", CheckKind::Lint, CheckStatus::Fail, Some(1)),
            receipt_check("types", CheckKind::Types, CheckStatus::Pass, Some(0)),
        ],
        fail,
    );
    let mixed = mixed_not_run_report();
    let mixed_receipt = receipt(
        ResultWord::from(mixed.status),
        vec![
            receipt_check("lint", CheckKind::Lint, CheckStatus::Fail, Some(1)),
            receipt_check("types", CheckKind::Types, CheckStatus::NotRun, None),
        ],
        mixed,
    );
    let not_run = not_run_report();
    let not_run_receipt = receipt(ResultWord::from(not_run.status), Vec::new(), not_run);
    let risk = risk_matched_report();
    let risk_receipt = receipt(
        ResultWord::from(risk.status),
        vec![
            receipt_check("lint", CheckKind::Lint, CheckStatus::Pass, Some(0)),
            receipt_check("format", CheckKind::Format, CheckStatus::Pass, Some(0)),
        ],
        risk,
    );
    vec![
        ("run-report.risk-matched", json(risk_matched_report())),
        (
            "run-report.risk-protected-builtin",
            json(risk_protected_builtin_report()),
        ),
        ("run-report.risk-escalated", json(risk_escalated_report())),
        (
            "run-report.risk-escalated-unavailable",
            json(risk_escalated_unavailable_report()),
        ),
        ("run-report.risk-none", json(risk_none_report())),
        ("run-report.policy", json(policy_report())),
        ("run-report.risk-read", json(risk_read_report())),
        (
            "run-report.risk-base-unreadable",
            json(risk_base_unreadable_report()),
        ),
        ("receipt.risk", json(risk_receipt)),
        ("run-report.pass", json(pass_report())),
        ("run-report.warn", json(warn_report())),
        ("run-report.fail", json(fail_report())),
        (
            "run-report.finding-about-the-run",
            json(about_the_run_report()),
        ),
        ("run-report.not-run-no-start", json(not_run_report())),
        ("run-report.not-run-mixed", json(mixed_not_run_report())),
        ("run-report.finding-no-location", json(no_location_report())),
        ("run-report.fail-output", json(fail_output_report())),
        ("run-report.staged", json(staged_report())),
        ("run-report.regenerated-differs", json(regenerated_report())),
        ("run-report.clean-tree-dirty", json(clean_tree_report())),
        ("describe.garita", json(describe("0.0.0"))),
        ("receipt.fail", json(fail_receipt)),
        ("receipt.not-run-mixed", json(mixed_receipt)),
        ("receipt.not-run", json(not_run_receipt)),
    ]
}

/// The policy and judge goldens, validated against agent-cli-kit RFC-7's released schemas.
fn policy_and_judge_cases() -> Vec<(&'static str, serde_json::Value)> {
    vec![
        ("policy-report.refuse", json(policy_report())),
        ("policy-report.all-allow", json(policy_all_allow_report())),
        ("policy-report.ask", json(policy_ask_report())),
        ("policy-report.not-run", json(policy_not_run_report())),
        ("judge-report.allow", json(judge_allow_report())),
        ("judge-report.refuse", json(judge_refuse_report())),
        ("judge-report.not-run", json(judge_not_run_report())),
    ]
}

/// Query documents under `examples`, written by hand: garita reads them, never prints them.
const QUERIES: &[&str] = &[
    "query.judge-own-pins.json",
    "query.policy.json",
    "query.policy-garita-pins.json",
];

/// Goldens that the garita-cli tests write and compare, from the real command output.
const WRITTEN_BY_THE_CLI: &[&str] = &[
    "run-report.doctor-not-run.json",
    "run-report.doctor-pass.json",
    "run-report.hooks-install.json",
    "run-report.hooks-uninstall.json",
    "run-report.hook-missing-garita.json",
    "run-report.usage-error.json",
];

#[test]
fn examples_match_what_the_types_serialize() {
    let mut all = cases();
    all.extend(policy_and_judge_cases());
    let others: Vec<&str> = WRITTEN_BY_THE_CLI.iter().chain(QUERIES).copied().collect();
    goldens("tests/contract/examples", all, &others);
}

fn goldens(dir: &str, cases: Vec<(&'static str, serde_json::Value)>, others: &[&str]) {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(dir);
    // GARITA_UPDATE_GOLDEN=1 rewrites the goldens instead of comparing, so a contract change is reviewed as a diff.
    let update = std::env::var("GARITA_UPDATE_GOLDEN").is_ok_and(|v| v == "1");
    if update {
        fs::create_dir_all(&dir).unwrap();
    }
    let mut produced = BTreeSet::new();
    for (name, value) in cases {
        let file = format!("{name}.json");
        let text = format!("{}\n", serde_json::to_string_pretty(&value).unwrap());
        let path = dir.join(&file);
        if update {
            fs::write(&path, &text).unwrap();
        } else {
            let golden = fs::read_to_string(&path)
                .unwrap_or_else(|e| panic!("golden {file} is missing: {e}"));
            assert_eq!(golden, text, "golden {file} differs");
        }
        produced.insert(file);
    }
    let on_disk: BTreeSet<String> = fs::read_dir(&dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .filter(|name| !others.contains(&name.as_str()))
        .collect();
    if update {
        for stale in on_disk.difference(&produced) {
            fs::remove_file(dir.join(stale)).unwrap();
        }
    } else {
        assert_eq!(
            on_disk, produced,
            "examples/ holds files the test does not produce"
        );
    }
}

#[test]
fn a_receipt_and_its_report_agree_on_every_check() {
    let statuses = |checks: &serde_json::Value| -> Vec<(String, String)> {
        checks
            .as_array()
            .unwrap()
            .iter()
            .map(|c| (c["name"].to_string(), c["status"].to_string()))
            .collect()
    };
    for (name, value) in cases() {
        if name.starts_with("receipt.") {
            assert_eq!(
                statuses(&value["checks"]),
                statuses(&value["report"]["checks"]),
                "{name}"
            );
        }
    }
}

#[test]
fn a_finding_names_a_check_that_the_report_lists() {
    let mut seen = 0;
    for (name, value) in cases() {
        let report = if name.starts_with("receipt.") {
            &value["report"]
        } else if name.starts_with("run-report.") {
            &value
        } else {
            continue;
        };
        let names: Vec<&serde_json::Value> = report["checks"]
            .as_array()
            .unwrap()
            .iter()
            .map(|c| &c["name"])
            .collect();
        for f in report["findings"].as_array().unwrap() {
            if let Some(check) = f.get("check") {
                seen += 1;
                assert!(names.contains(&check), "{name}: {f}");
            }
        }
    }
    assert!(seen > 0);
}

/// Whether garita wrote a finding's message itself, rather than passing on a tool's diagnostic.
fn garitas_own(rule: &str) -> bool {
    !rule.contains('/')
        || rule.starts_with("doctor/")
        || ["/unrecognized-output", "/failed", "/task-failed"]
            .iter()
            .any(|s| rule.ends_with(s))
}

#[test]
fn no_golden_error_or_garita_message_has_a_newline() {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/contract/examples");
    let mut seen = 0;
    for entry in fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        let value: serde_json::Value =
            serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
        let report = value.get("report").unwrap_or(&value);
        if let Some(error) = report.get("error").and_then(|e| e.as_str()) {
            seen += 1;
            assert!(!error.contains('\n'), "{}: {error}", path.display());
        }
        for f in report["findings"].as_array().into_iter().flatten() {
            let rule = f["rule"].as_str().unwrap_or_default();
            let message = f["message"].as_str().unwrap_or_default();
            assert!(
                !garitas_own(rule) || !message.contains('\n'),
                "{}: {rule}: {message}",
                path.display()
            );
        }
    }
    assert!(seen > 0);
}

fn contract_files(dir: &str) -> Vec<(String, String)> {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/contract")
        .join(dir);
    let mut found: Vec<(String, String)> = fs::read_dir(dir)
        .unwrap()
        .map(|e| {
            let path = e.unwrap().path();
            let name = path.file_name().unwrap().to_string_lossy().into_owned();
            (name, fs::read_to_string(&path).unwrap())
        })
        .collect();
    found.sort();
    found
}

#[test]
fn rfc_7_s3_every_valid_query_document_parses() {
    let queries: Vec<(String, String)> = contract_files("examples")
        .into_iter()
        .filter(|(name, _)| name.starts_with("query."))
        .collect();
    assert_eq!(queries.len(), QUERIES.len());
    for (name, text) in queries {
        let q = query::parse(&text).unwrap_or_else(|e| panic!("{name}: {}", e.message));
        let judge = name.contains("judge");
        assert_eq!(q.query == QueryKind::Judge, judge, "{name}");
        assert!(
            q.paths.iter().all(|p| p.content.is_some() == judge),
            "{name}"
        );
    }
}

#[test]
fn rfc_7_s3_every_invalid_query_document_is_a_usage_error() {
    let invalid = contract_files("invalid");
    assert!(!invalid.is_empty());
    for (name, text) in invalid {
        let e = query::parse(&text).expect_err(&name);
        assert!(e.is(garita_core::report::ErrorKind::Usage), "{name}");
    }
}

/// RFC-7 §2's reader rules a schema cannot hold, checked on every judge golden.
#[test]
fn rfc_7_s2_every_judge_report_reads_whole() {
    for (name, value) in policy_and_judge_cases()
        .into_iter()
        .filter(|(n, _)| n.starts_with("judge-"))
    {
        let report: Report = serde_json::from_value(value.clone()).unwrap();
        let Some(verdict) = &report.verdict else {
            assert_eq!(report.exit_code(), 2, "{name}");
            assert!(!report.blocking, "{name}");
            continue;
        };
        assert!(verdict.well_formed(), "{name}");
        let blocks = verdict.kind != Kind::Allow;
        assert_eq!(report.blocking, blocks, "{name}");
        assert_eq!(report.exit_code(), u8::from(blocks), "{name}");
        let judged = &report.judge.as_ref().unwrap().paths;
        let mut seen = BTreeSet::new();
        for (bound, path) in verdict.bound.iter().zip(judged) {
            assert!(seen.insert(&bound.path), "{name}: {} twice", bound.path);
            assert_eq!(
                (&bound.path, &bound.sha256),
                (&path.path, &path.sha256),
                "{name}"
            );
            assert!(
                path.verdict <= verdict.kind,
                "{name}: a path stricter than the call"
            );
            assert!(value["judge"]["paths"][0].get("mode").is_none());
        }
        assert_eq!(verdict.bound.len(), judged.len(), "{name}");
        assert_eq!(report.examined.get("paths"), Some(&(judged.len() as u64)));
    }
}

/// RFC-7 §2's reader rules a schema cannot hold, checked on every policy golden.
#[test]
fn rfc_7_s2_every_policy_report_reads_whole() {
    for (name, value) in policy_and_judge_cases()
        .into_iter()
        .filter(|(n, _)| n.starts_with("policy-"))
    {
        let report: Report = serde_json::from_value(value).unwrap();
        let Some(policy) = &report.policy else {
            assert_eq!(report.exit_code(), 2, "{name}");
            assert!(!report.blocking, "{name}");
            continue;
        };
        let blocks = policy.paths.iter().any(|p| p.kind != Kind::Allow);
        assert_eq!(report.blocking, blocks, "{name}");
        assert_eq!(report.exit_code(), u8::from(blocks), "{name}");
        assert_eq!(
            report.examined.get("paths"),
            Some(&(policy.paths.len() as u64))
        );
        let mut seen = BTreeSet::new();
        for p in &policy.paths {
            assert!(seen.insert(&p.path), "{name}: {} twice", p.path);
            match p.kind {
                Kind::Ask => assert!(
                    p.whom.as_ref().is_some_and(|w| !w.is_empty()) && policy.person.is_some(),
                    "{name}"
                ),
                _ => assert!(p.whom.is_none(), "{name}"),
            }
        }
    }
}

#[test]
fn describe_declares_the_vendored_contract_version() {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/contract/VERSION");
    let text = fs::read_to_string(path).unwrap();
    let tag = text.split_whitespace().next().unwrap();
    let release = tag.trim_start_matches('v');
    let mut parts = release.split('.');
    let major = parts.next().unwrap();
    let minor = parts.next().unwrap();
    let candidate = format!("{major}.{minor}");
    // RFC-8 §5: a tool prints a minor only once it passes that minor's runner, so a candidate is not it yet.
    if release.contains('-') {
        assert_ne!(CONTRACT_VERSION, candidate);
    } else {
        assert_eq!(CONTRACT_VERSION, candidate);
    }
}
