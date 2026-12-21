use super::*;
use crate::risk::{Person, Session};

const RFC1_EXAMPLE: &str = r#"
schema_version: 1
requires: ">=0.1.0"          # the oldest garita that may run this config

triggers:
  commit: { scope: staged,   budget: { duration: 3s } }
  push:   { scope: affected, budget: { duration: 60s } }
  ci:     { scope: all,      budget: { duration: 10m } }
  merge:  { scope: all, worktree: merged }

budgets:
  on_exceed: demote          # warn | fail | demote
  regression: { window: 20, threshold: 25% }

on_crash: warn              # warn | fail
timeout: { factor: 10 }     # a check is killed at this multiple of its budget
receipts: { keep: 200 }

merge:
  mode: status               # admin | status | auto
  method: squash

evidence:
  accept: ci                 # ci | local | any

checks:
  lint:
    run: oxlint {files}
    parser: oxlint
    globs: ["**/*.{ts,tsx}"]
    budget: { duration: 1s }
    on: [commit, push, ci]
  format:
    run: oxfmt --check {files}
    parser: oxfmt
    budget: { duration: 1s }
    on: [commit, push, ci]
  types:
    run: turbo type-check {affected}
    parser: tsc
    via: turbo
    budget: { duration: 20s }
    on: [push, ci]
  test:
    run: turbo test {affected}
    parser: vitest
    via: turbo
    budget: { duration: 45s }
    on: [push, ci]
  records:
    native: urzua
    budget: { duration: 1s }
    on: [commit, ci]
  clean-tree:
    builtin: clean-tree
    on: [push, ci, merge]
"#;

const RFC2_EXAMPLE: &str = r#"
schema_version: 1
checks:
  lint:
    run: oxlint {files}
    parser: oxlint
    partition: { by: dir, roots: ["packages/*"] }
    exclude: ["packages/docs/**"]
  types:
    run: turbo type-check {affected}
    parser: tsc
    via: turbo
  records:
    native: urzua
"#;

fn ok(yaml: &str) -> Config {
    match Config::parse(yaml) {
        Ok(c) => c,
        Err(e) => panic!("{e}"),
    }
}

fn errs(yaml: &str) -> Vec<ConfigError> {
    Config::parse(yaml).unwrap_err().0
}

fn paths(yaml: &str) -> Vec<String> {
    errs(yaml).iter().map(|e| e.path().to_string()).collect()
}

fn with_check(body: &str) -> String {
    format!("schema_version: 1\nchecks:\n  c:\n{body}")
}

#[test]
fn rfc1_example_parses_as_written() {
    let c = ok(RFC1_EXAMPLE);
    assert_eq!(c.trigger(Trigger::Merge).worktree, Worktree::Merged);
    assert_eq!(c.trigger(Trigger::Push).worktree, Worktree::Current);
    let clean = c.check("clean-tree").unwrap();
    assert_eq!(
        clean.form,
        CheckForm::Builtin {
            builtin: Builtin::CleanTree,
            settings: None,
            regenerate: None,
        }
    );
    assert_eq!(clean.on, [Trigger::Push, Trigger::Ci, Trigger::Merge]);
    assert_eq!(
        c.requires.as_ref().map(|r| r.text.as_str()),
        Some(">=0.1.0")
    );
    assert_eq!(
        c.trigger(Trigger::Push),
        TriggerConfig {
            scope: ScopeKind::Affected,
            budget: Some(Budget {
                duration: Duration::from_secs(60)
            }),
            worktree: Worktree::Current,
        }
    );
    assert_eq!(
        c.trigger(Trigger::Ci).budget.map(|b| b.duration),
        Some(Duration::from_secs(600))
    );
    assert_eq!(c.trigger(Trigger::Merge).budget, None);
    assert_eq!(c.budgets.on_exceed, OnExceed::Demote);
    assert_eq!(
        c.budgets.regression,
        Some(Regression {
            window: Some(20),
            threshold_percent: Some(25.0)
        })
    );
    assert_eq!(c.on_crash, OnCrash::Warn);
    assert_eq!(c.timeout_factor, 10.0);
    assert_eq!(c.receipts_keep, 200);
    assert_eq!(c.merge.mode, MergeMode::Status);
    assert_eq!(c.merge.method.as_deref(), Some("squash"));
    assert_eq!(c.evidence_accept, EvidenceAccept::Ci);
    let names: Vec<&str> = c.checks.iter().map(|c| c.name.as_str()).collect();
    assert_eq!(
        names,
        ["lint", "format", "types", "test", "records", "clean-tree"]
    );
    let lint = c.check("lint").unwrap();
    assert_eq!(lint.globs, ["**/*.{ts,tsx}"]);
    assert!(matches!(&lint.form, CheckForm::Run { parser, .. } if parser == "oxlint"));
    assert_eq!(c.check("types").unwrap().via.as_deref(), Some("turbo"));
    assert_eq!(
        c.check("records").unwrap().form,
        CheckForm::Native {
            tool: "urzua".into()
        }
    );
    assert_eq!(
        c.check("records").unwrap().on,
        [Trigger::Commit, Trigger::Ci]
    );
}

#[test]
fn rfc2_example_parses() {
    let c = ok(RFC2_EXAMPLE);
    let lint = c.check("lint").unwrap();
    assert_eq!(
        lint.partition,
        Some(Partition {
            roots: vec!["packages/*".into()]
        })
    );
    assert_eq!(lint.exclude, ["packages/docs/**"]);
    assert_eq!(lint.on, Trigger::ALL);
    assert_eq!(c.check("types").unwrap().via.as_deref(), Some("turbo"));
    assert!(matches!(
        c.check("records").unwrap().form,
        CheckForm::Native { .. }
    ));
}

#[test]
fn schema_version_alone_is_a_valid_config_with_defaults() {
    let c = ok("schema_version: 1\n");
    assert_eq!(c.requires, None);
    assert_eq!(c.trigger(Trigger::Commit).scope, ScopeKind::Staged);
    assert_eq!(c.trigger(Trigger::Push).scope, ScopeKind::Changed);
    assert_eq!(c.trigger(Trigger::Ci).scope, ScopeKind::All);
    assert_eq!(c.trigger(Trigger::Merge).scope, ScopeKind::All);
    assert_eq!(c.budgets.on_exceed, OnExceed::Warn);
    assert_eq!(c.budgets.regression, None);
    assert_eq!(c.on_crash, OnCrash::Warn);
    assert_eq!(c.timeout_factor, DEFAULT_TIMEOUT_FACTOR);
    assert_eq!(c.receipts_keep, DEFAULT_RECEIPTS_KEEP);
    assert_eq!(
        c.merge,
        MergeConfig {
            mode: MergeMode::Status,
            method: None
        }
    );
    assert_eq!(c.evidence_accept, EvidenceAccept::Ci);
    assert!(c.checks.is_empty());
}

#[test]
fn schema_version_is_required_and_must_be_one() {
    assert_eq!(paths("checks: {}\n"), ["schema_version"]);
    assert!(matches!(errs("")[..], [ConfigError::Type { .. }]));
    assert_eq!(paths("schema_version: 2\n"), ["schema_version"]);
    assert_eq!(paths("schema_version: '1'\n"), ["schema_version"]);
    let message = errs("schema_version: 2\n")[0].to_string();
    assert!(message.contains("not 2"), "{message}");
}

#[test]
fn invalid_yaml_is_a_syntax_error() {
    assert!(matches!(
        errs("schema_version: [1\n")[..],
        [ConfigError::Syntax { .. }]
    ));
}

#[test]
fn unknown_keys_are_errors_at_every_level() {
    let yaml = r#"
schema_version: 1
rigor: high
triggers: { deploy: {}, push: { scope: all, extra: 1 } }
budgets: { on_exceed: warn, x: 1 }
timeout: { factor: 2, y: 1 }
receipts: { keep: 3, z: 1 }
merge: { w: 1 }
evidence: { v: 1 }
checks:
  c:
    run: x
    u: 1
    budget: { duration: 1s, files: 3 }
    partition: { by: dir, roots: [a], t: 1 }
"#;
    assert_eq!(
        paths(yaml),
        [
            "rigor",
            "triggers.deploy",
            "triggers.push.extra",
            "budgets.x",
            "timeout.y",
            "receipts.z",
            "merge.w",
            "evidence.v",
            "checks.c.u",
            "checks.c.partition.t",
            "checks.c.budget.files",
        ]
    );
    let message = errs("schema_version: 1\nrigor: high\n")[0].to_string();
    assert!(message.starts_with("rigor: unknown key; the keys allowed here are schema_version"));
}

#[test]
fn reports_every_problem_not_just_the_first() {
    let yaml = r#"
schema_version: 3
requires: "^1"
on_crash: explode
timeout: { factor: 0 }
receipts: { keep: -1 }
budgets: { on_exceed: never, regression: { window: 0, threshold: lots } }
merge: { mode: yolo, method: "" }
evidence: { accept: none }
triggers: { commit: { scope: everything, budget: { duration: 3 } }, ci: { budget: {} } }
"#;
    assert_eq!(
        paths(yaml),
        [
            "schema_version",
            "requires",
            "triggers.commit.scope",
            "triggers.commit.budget.duration",
            "triggers.ci.budget.duration",
            "budgets.on_exceed",
            "budgets.regression.window",
            "budgets.regression.threshold",
            "on_crash",
            "timeout.factor",
            "receipts.keep",
            "merge.mode",
            "merge.method",
            "evidence.accept",
        ]
    );
}

#[test]
fn wrong_shapes_are_type_errors() {
    for (yaml, path) in [
        ("schema_version: 1\ntriggers: []\n", "triggers"),
        ("schema_version: 1\nchecks: [a]\n", "checks"),
        ("schema_version: 1\nchecks: { c: run }\n", "checks.c"),
        ("schema_version: 1\nbudgets: 3\n", "budgets"),
        (
            "schema_version: 1\ntimeout: { factor: fast }\n",
            "timeout.factor",
        ),
    ] {
        let found = errs(yaml);
        assert_eq!(found.len(), 1, "{yaml}");
        assert!(
            matches!(&found[0], ConfigError::Type { path: p, .. } if p == path),
            "{yaml}"
        );
    }
}

#[test]
fn a_fractional_timeout_factor_is_kept() {
    assert_eq!(
        ok("schema_version: 1\ntimeout: { factor: 1.5 }\n").timeout_factor,
        1.5
    );
}

#[test]
fn a_check_needs_exactly_one_form() {
    assert_eq!(paths(&with_check("    on: [ci]\n")), ["checks.c.run"]);
    assert_eq!(
        paths(&with_check("    run: x\n    native: urzua\n")),
        ["checks.c"]
    );
    assert_eq!(
        paths(&with_check("    native: urzua\n    parser: oxlint\n")),
        ["checks.c.parser"]
    );
    assert_eq!(paths(&with_check("    native: ''\n")), ["checks.c.native"]);
}

#[test]
fn a_native_check_takes_no_task_runner_and_no_partition() {
    assert_eq!(
        paths(&with_check("    native: urzua\n    via: turbo\n")),
        ["checks.c.via"]
    );
    assert_eq!(
        paths(&with_check(
            "    native: urzua\n    partition: { by: dir, roots: ['p/*'] }\n"
        )),
        ["checks.c.partition"]
    );
    ok(&with_check(
        "    native: urzua\n    globs: ['docs/**']\n    cwd: docs\n",
    ));
}

#[test]
fn a_run_check_without_a_parser_uses_exit_code() {
    let c = ok(&with_check("    run: cargo test\n"));
    match &c.checks[0].form {
        CheckForm::Run {
            run,
            command,
            parser,
        } => {
            assert_eq!(run, "cargo test");
            assert_eq!(parser, DEFAULT_PARSER);
            assert!(!command.has_placeholder());
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_bad_run_string_is_reported_at_run() {
    let found = errs(&with_check("    run: \"oxlint --files={files}\"\n"));
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].path(), "checks.c.run");
    assert!(found[0].to_string().contains("argument on its own"));
    assert_eq!(
        paths(&with_check("    run: \"sh -c 'a\"\n")),
        ["checks.c.run"]
    );
    assert_eq!(paths(&with_check("    run: \"  \"\n")), ["checks.c.run"]);
}

#[test]
fn check_fields_parse() {
    let c = ok(&with_check(
        "    run: x {files}\n    kind: types\n    on_exceed: fail\n    advisory: true\n    \
         budget: { duration: 500ms }\n    on: [ci, commit]\n",
    ));
    let check = &c.checks[0];
    assert_eq!(check.kind, Some(CheckKind::Types));
    assert_eq!(check.on_exceed, Some(OnExceed::Fail));
    assert!(check.advisory);
    assert_eq!(
        check.budget.map(|b| b.duration),
        Some(Duration::from_millis(500))
    );
    assert_eq!(check.on, [Trigger::Commit, Trigger::Ci]);
    assert!(check.globs.is_empty());
}

#[test]
fn min_severity_defaults_to_info_and_takes_three_values() {
    assert_eq!(
        ok(&with_check("    run: x\n")).checks[0].min_severity,
        Severity::Info
    );
    for (word, severity) in [
        ("error", Severity::Error),
        ("warning", Severity::Warning),
        ("info", Severity::Info),
    ] {
        let c = ok(&with_check(&format!(
            "    run: x\n    min_severity: {word}\n"
        )));
        assert_eq!(c.checks[0].min_severity, severity);
    }
    for bad in ["warn", "3", "[error]"] {
        assert_eq!(
            paths(&with_check(&format!(
                "    run: x\n    min_severity: {bad}\n"
            ))),
            ["checks.c.min_severity"]
        );
    }
}

#[test]
fn check_field_errors_are_all_reported() {
    let yaml = with_check(
        "    run: x\n    kind: style\n    on_exceed: maybe\n    advisory: yes\n    \
         globs: [a, 1, '']\n    exclude: b\n    via: 3\n    budget: { duration: 1.5s }\n",
    );
    assert_eq!(
        paths(&yaml),
        [
            "checks.c.globs[1]",
            "checks.c.globs[2]",
            "checks.c.exclude",
            "checks.c.via",
            "checks.c.kind",
            "checks.c.budget.duration",
            "checks.c.on_exceed",
            "checks.c.advisory",
        ]
    );
}

#[test]
fn on_must_be_a_non_empty_list_of_distinct_triggers() {
    assert_eq!(
        paths(&with_check("    run: x\n    on: []\n")),
        ["checks.c.on"]
    );
    assert_eq!(
        paths(&with_check("    run: x\n    on: ci\n")),
        ["checks.c.on"]
    );
    assert_eq!(
        paths(&with_check("    run: x\n    on: [ci, deploy, ci]\n")),
        ["checks.c.on[1]", "checks.c.on[2]"]
    );
}

#[test]
fn partition_needs_by_dir_and_roots() {
    let p = |body: &str| paths(&with_check(&format!("    run: x\n    partition: {body}\n")));
    assert_eq!(p("{ roots: [a] }"), ["checks.c.partition.by"]);
    assert_eq!(p("{ by: package, roots: [a] }"), ["checks.c.partition.by"]);
    assert_eq!(p("{ by: dir }"), ["checks.c.partition.roots"]);
    assert_eq!(p("{ by: dir, roots: [] }"), ["checks.c.partition.roots"]);
    assert_eq!(p("dir"), ["checks.c.partition"]);
}

#[test]
fn errors_name_their_path_in_the_message() {
    for e in errs(&with_check("    run: x\n    on: []\n    kind: z\n")) {
        assert!(e.to_string().starts_with(e.path()), "{e}");
    }
    let all = Config::parse(&with_check("    on: []\n")).unwrap_err();
    assert_eq!(all.0.len(), 2);
    assert!(!all.to_string().contains('\n'));
}

fn check_with(budget: Option<u64>, on: Vec<Trigger>, on_exceed: Option<OnExceed>) -> Check {
    Check {
        name: "c".into(),
        form: CheckForm::Native { tool: "t".into() },
        globs: Vec::new(),
        exclude: Vec::new(),
        partition: None,
        via: None,
        cwd: None,
        kind: None,
        budget: budget.map(|s| Budget {
            duration: Duration::from_secs(s),
        }),
        on_exceed,
        stage: None,
        on,
        advisory: false,
        min_severity: Severity::Info,
        session: None,
        system1: None,
    }
}

#[test]
fn effective_on_exceed_prefers_the_check() {
    let c = ok("schema_version: 1\nbudgets: { on_exceed: demote }\n");
    assert_eq!(
        c.on_exceed(&check_with(None, vec![], None)),
        OnExceed::Demote
    );
    assert_eq!(
        c.on_exceed(&check_with(None, vec![], Some(OnExceed::Fail))),
        OnExceed::Fail
    );
}

#[test]
fn timeout_uses_check_then_trigger_budget_then_ten_minutes() {
    let c = ok(
        "schema_version: 1\ntimeout: { factor: 3 }\ntriggers: { push: { budget: { duration: 60s } } }\n",
    );
    let with_budget = check_with(Some(2), vec![], None);
    let without = check_with(None, vec![], None);
    assert_eq!(
        c.timeout(&with_budget, Trigger::Push),
        Duration::from_secs(6)
    );
    assert_eq!(c.timeout(&without, Trigger::Push), Duration::from_secs(180));
    assert_eq!(c.timeout(&without, Trigger::Commit), DEFAULT_TIMEOUT);
    assert_eq!(DEFAULT_TIMEOUT, Duration::from_secs(600));
}

#[test]
fn timeout_saturates_instead_of_overflowing() {
    let c = ok("schema_version: 1\ntimeout: { factor: 1.0e300 }\n");
    assert_eq!(
        c.timeout(&check_with(Some(1), vec![], None), Trigger::Ci),
        Duration::MAX
    );
}

#[test]
fn next_trigger_follows_the_checks_own_on_list() {
    let check = check_with(None, vec![Trigger::Commit, Trigger::Ci], None);
    assert_eq!(check.next_trigger(Trigger::Commit), Some(Trigger::Ci));
    assert_eq!(check.next_trigger(Trigger::Ci), None);
    assert_eq!(check.next_trigger(Trigger::Push), Some(Trigger::Ci));
}

#[test]
fn requires_is_checked_against_a_version() {
    let c = ok("schema_version: 1\nrequires: '>=0.1.0'\n");
    let req = c.requires.unwrap();
    assert_eq!(satisfies(&req, "0.1.0"), Ok(true));
    assert_eq!(satisfies(&req, "0.0.9"), Ok(false));
}

#[test]
fn trigger_worktree_is_current_or_merged_on_any_trigger() {
    let c = ok("schema_version: 1\ntriggers: { ci: { worktree: merged } }\n");
    assert_eq!(c.trigger(Trigger::Ci).worktree, Worktree::Merged);
    assert_eq!(c.trigger(Trigger::Ci).scope, ScopeKind::All);
    assert_eq!(c.trigger(Trigger::Merge).worktree, Worktree::Current);
    assert_eq!(
        paths("schema_version: 1\ntriggers: { merge: { worktree: main } }\n"),
        ["triggers.merge.worktree"]
    );
}

#[test]
fn a_builtin_check_parses() {
    let c = ok(&with_check(
        "    builtin: clean-tree\n    kind: other\n    on: [ci]\n",
    ));
    assert_eq!(
        c.checks[0].form,
        CheckForm::Builtin {
            builtin: Builtin::CleanTree,
            settings: None,
            regenerate: None,
        }
    );
    assert_eq!(c.checks[0].kind, Some(CheckKind::Other));
}

#[test]
fn an_unknown_builtin_lists_the_known_ones() {
    let found = errs(&with_check("    builtin: tidy\n"));
    assert_eq!(found.len(), 1);
    assert!(matches!(&found[0], ConfigError::Invalid { path, .. } if path == "checks.c.builtin"));
    assert!(
        found[0]
            .to_string()
            .contains("the known builtins are clean-tree")
    );
}

#[test]
fn a_builtin_check_rejects_input_and_parser_keys() {
    let yaml = with_check(
        "    builtin: clean-tree\n    parser: x\n    globs: [a]\n    exclude: [b]\n    \
         partition: { by: dir, roots: [p] }\n    via: turbo\n    cwd: x\n",
    );
    assert_eq!(
        paths(&yaml),
        [
            "checks.c.parser",
            "checks.c.globs",
            "checks.c.partition",
            "checks.c.via",
            "checks.c.exclude",
            "checks.c.cwd",
        ]
    );
}

#[test]
fn only_one_form_may_be_declared() {
    let found = errs(&with_check("    run: x\n    builtin: clean-tree\n"));
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].path(), "checks.c");
    assert!(found[0].to_string().contains("not `run` and `builtin`"));
    assert_eq!(
        paths(&with_check(
            "    run: x\n    native: u\n    builtin: clean-tree\n"
        )),
        ["checks.c"]
    );
}

#[test]
fn on_is_stored_in_trigger_order_and_demotes_only_later() {
    let c = ok(&with_check("    run: x\n    on: [merge, ci, commit]\n"));
    let check = &c.checks[0];
    assert_eq!(check.on, [Trigger::Commit, Trigger::Ci, Trigger::Merge]);
    assert_eq!(check.next_trigger(Trigger::Commit), Some(Trigger::Ci));
    assert_eq!(check.next_trigger(Trigger::Ci), Some(Trigger::Merge));
    assert_eq!(check.next_trigger(Trigger::Push), Some(Trigger::Ci));
    assert_eq!(check.next_trigger(Trigger::Merge), None);
    let reversed = ok(&with_check("    run: x\n    on: [ci, commit]\n"));
    assert_eq!(reversed.checks[0].next_trigger(Trigger::Ci), None);
}

#[test]
fn a_zero_duration_is_rejected_in_a_config() {
    let found = errs(&with_check("    run: x\n    budget: { duration: 0s }\n"));
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].path(), "checks.c.budget.duration");
    assert!(found[0].to_string().contains("greater than zero"));
    assert_eq!(
        paths("schema_version: 1\ntriggers: { ci: { budget: { duration: 0ms } } }\n"),
        ["triggers.ci.budget.duration"]
    );
}

#[test]
fn yaml_tags_are_rejected_at_their_path() {
    let found = errs(&with_check("    run: !foo x\n"));
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].path(), "checks.c.run");
    assert!(found[0].to_string().contains("!foo"), "{}", found[0]);
    assert_eq!(
        paths("schema_version: 1\nchecks:\n  c:\n    run: x\n    on: [ci, !t push]\n"),
        ["checks.c.on[1]"]
    );
    assert_eq!(paths("schema_version: !v 1\n"), ["schema_version"]);
}

#[test]
fn anchors_and_aliases_are_accepted() {
    let c = ok("schema_version: 1\nchecks:\n  a: &base\n    run: x\n    on: [ci]\n  b: *base\n");
    assert_eq!(c.checks.len(), 2);
    assert_eq!(c.checks[1].on, [Trigger::Ci]);
}

#[test]
fn a_check_name_that_reads_as_a_flag_is_rejected() {
    for name in ["--all", "-x", "a b", "", "lint!"] {
        let yaml = format!("schema_version: 1\nchecks:\n  \"{name}\":\n    run: x\n");
        let errors = Config::parse(&yaml).unwrap_err();
        assert!(
            errors
                .0
                .iter()
                .any(|e| e.to_string().contains("check name")),
            "{name:?}: {errors}"
        );
    }
    let ok = "schema_version: 1\nchecks:\n  clean-tree_2.x:\n    run: x\n";
    assert!(Config::parse(ok).is_ok());
}

#[test]
fn cwd_is_a_normalised_repository_relative_directory() {
    let c = Config::parse(&with_check("    run: x\n    cwd: ./tools//lint/\n")).unwrap();
    assert_eq!(c.check("c").unwrap().cwd.as_deref(), Some("tools/lint"));
    let c = Config::parse(&with_check("    run: x\n    cwd: .\n")).unwrap();
    assert_eq!(c.check("c").unwrap().cwd, None);
    for bad in ["/abs", "a/../b", "..", "a\\\\b"] {
        let yaml = with_check(&format!("    run: x\n    cwd: '{bad}'\n"));
        assert_eq!(paths(&yaml), ["checks.c.cwd"], "{bad}");
    }
}

#[test]
fn cwd_and_partition_do_not_combine() {
    let yaml = with_check("    run: x\n    cwd: a\n    partition: { by: dir, roots: [p] }\n");
    assert_eq!(paths(&yaml), ["checks.c.cwd"]);
}

#[test]
fn via_names_turbo_only() {
    let yaml = with_check("    run: nx run {affected}\n    via: nx\n");
    assert_eq!(paths(&yaml), ["checks.c.via"]);
    assert!(
        errs(&yaml)[0]
            .to_string()
            .contains("the only one is `turbo`")
    );
}

#[test]
fn affected_needs_a_task_runner() {
    let yaml = with_check("    run: tool {affected}\n");
    assert_eq!(paths(&yaml), ["checks.c.run"]);
    assert!(errs(&yaml)[0].to_string().contains("add `via: turbo`"));
    assert!(Config::parse(&with_check("    run: turbo t {affected}\n    via: turbo\n")).is_ok());
}

#[test]
fn a_check_may_be_named_garita() {
    assert!(Config::parse("schema_version: 1\nchecks:\n  garita:\n    run: x\n").is_ok());
}

#[test]
fn the_rfc1_example_requires_the_running_version() {
    let c = ok(RFC1_EXAMPLE);
    let requires = c.requires.as_ref().unwrap();
    assert_eq!(satisfies(requires, env!("CARGO_PKG_VERSION")), Ok(true));
}

#[test]
fn a_command_that_starts_with_a_placeholder_has_no_program() {
    let e = errs(&with_check("    run: '{files}'\n"));
    assert_eq!(e.len(), 1, "{e:?}");
    assert!(
        e[0].to_string().contains("must start with a program"),
        "{e:?}"
    );
    assert_eq!(e[0].path(), "checks.c.run");
}

fn with_risk(body: &str) -> String {
    format!("schema_version: 1\nrisk:\n{body}")
}

const RISK_EXAMPLE: &str = r#"
schema_version: 1
risk:
  classes:
    - { name: routine,  approvals: 0 }
    - { name: core }
    - { name: guarded,  author_counts: true, evidence: { accept: ci } }
  default: core
  protected: ["deploy/**"]
  enforce: false
  match:
    - { paths: ["docs/**", "**/*.md"], class: routine }
    - { paths: ["crates/core/**"], class: core }
    - { paths: ["crates/signing/**", "crates/auth/**"], class: guarded }
"#;

#[test]
fn a_risk_section_parses_with_its_defaults() {
    let risk = ok(RISK_EXAMPLE).risk.unwrap();
    let names: Vec<&str> = risk.classes.iter().map(|c| c.name.as_str()).collect();
    assert_eq!(names, ["routine", "core", "guarded"]);
    assert_eq!(risk.classes[0].approvals, 0);
    assert_eq!(risk.classes[1].approvals, 1);
    assert_eq!(risk.classes[1].requires, 0);
    assert!(!risk.classes[1].author_counts);
    assert!(risk.classes[2].author_counts);
    assert_eq!(risk.classes[1].evidence, None);
    assert_eq!(risk.classes[2].evidence, Some(EvidenceAccept::Ci));
    assert_eq!(risk.default, Some(1));
    assert_eq!(risk.protected, ["deploy/**"]);
    assert!(!risk.enforce);
    assert_eq!(risk.rules.len(), 3);
    assert_eq!(risk.rules[2].class, 2);
    assert_eq!(risk.rules[0].paths, ["docs/**", "**/*.md"]);
}

#[test]
fn a_minimal_risk_section_enforces_and_has_no_default() {
    let risk = ok(&with_risk("  classes: [{ name: only }]\n"))
        .risk
        .unwrap();
    assert!(risk.enforce);
    assert_eq!(risk.default, None);
    assert_eq!(risk.default_class(), 0);
    assert!(risk.rules.is_empty() && risk.protected.is_empty());
    assert_eq!(ok("schema_version: 1\n").risk, None);
}

#[test]
fn risk_needs_at_least_one_class() {
    assert_eq!(paths(&with_risk("  enforce: true\n")), ["risk.classes"]);
    let e = errs(&with_risk("  classes: []\n"));
    assert_eq!(e[0].path(), "risk.classes");
    assert!(e[0].to_string().contains("at least one class"), "{e:?}");
    assert_eq!(paths(&with_risk("  classes: core\n")), ["risk.classes"]);
    assert_eq!(paths("schema_version: 1\nrisk: [a]\n"), ["risk"]);
}

#[test]
fn class_names_are_present_unique_and_not_blank() {
    let e = errs(&with_risk(
        "  classes: [{ name: a }, { approvals: 0 }, { name: ' ' }, { name: a }, { name: '' }]\n",
    ));
    let at: Vec<&str> = e.iter().map(ConfigError::path).collect();
    assert_eq!(
        at,
        [
            "risk.classes[1].name",
            "risk.classes[2].name",
            "risk.classes[3].name",
            "risk.classes[4].name",
        ]
    );
    assert!(e[1].to_string().contains("not blank"), "{}", e[1]);
    assert_eq!(
        e[2].to_string(),
        "risk.classes[3].name: `a` is already the name of risk.classes[0]"
    );
}

#[test]
fn class_fields_are_type_checked_and_unknown_keys_rejected() {
    let e = errs(&with_risk(
        "  classes:\n    - { name: a, approvals: -1, author_counts: maybe, evidence: { accept: never }, owner: x }\n",
    ));
    let at: Vec<&str> = e.iter().map(ConfigError::path).collect();
    assert_eq!(
        at,
        [
            "risk.classes[0].owner",
            "risk.classes[0].approvals",
            "risk.classes[0].author_counts",
            "risk.classes[0].evidence.accept",
        ]
    );
    assert_eq!(
        paths(&with_risk("  classes: [{ name: a }]\n  levels: 3\n")),
        ["risk.levels"]
    );
}

#[test]
fn a_class_session_is_refuse_or_ask_and_refuse_when_omitted() {
    let risk = ok(&with_risk(
        "  classes: [{ name: a }, { name: b, session: ask }, { name: c, session: refuse }]\n",
    ))
    .risk
    .unwrap();
    let sessions: Vec<Session> = risk.classes.iter().map(|c| c.session).collect();
    assert_eq!(sessions, [Session::Refuse, Session::Ask, Session::Refuse]);
    for bad in ["allow", "1", "{ mode: ask }"] {
        let e = errs(&with_risk(&format!(
            "  classes: [{{ name: a, session: {bad} }}]\n"
        )));
        assert_eq!(e.len(), 1, "{bad}: {e:?}");
        assert_eq!(e[0].path(), "risk.classes[0].session");
    }
}

const SCORER: &str = "  scorer:\n    run: score\n    system: 1\n    threshold: 0.8\n";

fn with_scorer(risk: &str, scorer: &str) -> String {
    format!("schema_version: 1\nrisk:\n{risk}checks:\n{scorer}")
}

#[test]
fn requires_two_is_an_error_until_a_system_2_check_can_be_declared() {
    let risk = ok(&with_risk("  classes: [{ name: a, requires: 0 }]\n")).risk;
    assert_eq!(risk.unwrap().classes[0].requires, 0);
    let e = errs(&with_risk("  classes: [{ name: a, requires: 2 }]\n"));
    assert_eq!(e.len(), 1, "{e:?}");
    assert_eq!(e[0].path(), "risk.classes[0].requires");
    let message = e[0].to_string();
    assert!(message.contains("none can yet"), "{message}");
    assert!(message.contains("set it to 0 or 1"), "{message}");
    for bad in ["3", "-1", "one"] {
        let e = errs(&with_risk(&format!(
            "  classes: [{{ name: a, requires: {bad} }}]\n"
        )));
        assert!(e[0].to_string().contains("a system: 0, 1 or 2"), "{e:?}");
    }
}

#[test]
fn requires_one_needs_an_enforced_system_1_check_at_ci_or_merge() {
    let class = "  classes: [{ name: a }, { name: b, requires: 1 }]\n";
    let refused = [
        String::new(),
        SCORER.to_string(),
        format!("{SCORER}    observe: false\n    on: [commit, push]\n"),
        format!("{SCORER}    observe: false\n    advisory: true\n"),
    ];
    for checks in &refused {
        let e = errs(&with_scorer(
            class,
            if checks.is_empty() { "  {}\n" } else { checks },
        ));
        let at: Vec<&str> = e.iter().map(ConfigError::path).collect();
        assert_eq!(at, ["risk.classes[1].requires"], "{checks}");
        assert!(e[0].to_string().contains("observe: false"), "{e:?}");
    }
    for on in ["[ci]", "[merge]", "[push, ci]"] {
        let c = ok(&with_scorer(
            class,
            &format!("{SCORER}    observe: false\n    on: {on}\n"),
        ));
        assert_eq!(c.risk.unwrap().classes[1].requires, 1);
    }
}

#[test]
fn a_system_1_check_declares_its_threshold_and_observes_by_default() {
    let c = ok(&format!("schema_version: 1\nchecks:\n{SCORER}"));
    let check = c.check("scorer").unwrap();
    assert_eq!(check.system(), 1);
    assert!(!check.enforces());
    let settings = check.system1.unwrap();
    assert_eq!((settings.threshold, settings.observe), (0.8, true));
    assert!(matches!(&check.form, CheckForm::Run { parser, .. } if parser == "exit-code"));
    let c = ok(&format!(
        "schema_version: 1\nchecks:\n{SCORER}    observe: false\n"
    ));
    let check = c.check("scorer").unwrap();
    assert!(check.enforces());
    for edge in ["0", "1", "0.0", "1.0"] {
        let yaml = format!(
            "schema_version: 1\nchecks:\n  s:\n    run: x\n    system: 1\n    threshold: {edge}\n"
        );
        assert!(ok(&yaml).checks[0].system1.is_some(), "{edge}");
    }
    let plain = ok(&with_check("    run: x\n    system: 0\n"));
    assert_eq!(
        (plain.checks[0].system(), plain.checks[0].system1),
        (0, None)
    );
    assert!(plain.checks[0].enforces());
}

#[test]
fn a_system_1_threshold_is_a_number_from_0_to_1() {
    for bad in ["1.01", "-0.1", "2", "high", ".nan", "[0.5]"] {
        let e = errs(&with_check(&format!(
            "    run: x\n    system: 1\n    threshold: {bad}\n"
        )));
        assert_eq!(e.len(), 1, "{bad}: {e:?}");
        assert_eq!(e[0].path(), "checks.c.threshold", "{bad}");
        assert!(e[0].to_string().contains("a number from 0 to 1"), "{e:?}");
    }
    let e = errs(&with_check("    run: x\n    system: 1\n"));
    assert_eq!(e[0].path(), "checks.c.threshold");
    assert!(matches!(e[0], ConfigError::Missing { .. }), "{e:?}");
    let e = errs(&with_check(
        "    run: x\n    system: 1\n    threshold: 0.5\n    observe: maybe\n",
    ));
    assert_eq!(e[0].path(), "checks.c.observe");
}

#[test]
fn system_1_keys_belong_to_a_system_1_run_check() {
    let cases = [
        ("    run: x\n    threshold: 0.5\n", "checks.c.threshold"),
        ("    run: x\n    observe: true\n", "checks.c.observe"),
        ("    run: x\n    system: 2\n", "checks.c.system"),
        ("    run: x\n    system: one\n", "checks.c.system"),
        (
            "    native: t\n    system: 1\n    threshold: 0.5\n",
            "checks.c.system",
        ),
        (
            "    run: x\n    parser: oxlint\n    system: 1\n    threshold: 0.5\n",
            "checks.c.parser",
        ),
        (
            "    run: x\n    via: turbo\n    system: 1\n    threshold: 0.5\n",
            "checks.c.via",
        ),
        (
            "    run: x\n    system: 0\n    observe: false\n",
            "checks.c.observe",
        ),
        (
            "    run: x\n    system: 1\n    threshold: 0.5\n    partition: { by: dir, roots: ['p/*'] }\n",
            "checks.c.partition",
        ),
        (
            "    run: x\n    system: 1\n    threshold: 0.5\n    min_severity: error\n",
            "checks.c.min_severity",
        ),
        (
            "    run: x {files}\n    system: 1\n    threshold: 0.5\n",
            "checks.c.run",
        ),
    ];
    for (body, path) in cases {
        let at: Vec<String> = errs(&with_check(body))
            .iter()
            .map(|e| e.path().to_string())
            .collect();
        assert!(at.iter().any(|p| p == path), "{body}: {at:?}");
    }
}

#[test]
fn default_and_match_classes_name_a_declared_class() {
    let e = errs(&with_risk(
        "  classes: [{ name: routine }, { name: core }]\n  default: high\n  match:\n    - { paths: [a/**], class: routine }\n    - { paths: [b/**], class: guarded }\n",
    ));
    let at: Vec<&str> = e.iter().map(ConfigError::path).collect();
    assert_eq!(at, ["risk.default", "risk.match[1].class"]);
    assert_eq!(
        e[0].to_string(),
        "risk.default: `high` is not a class in risk.classes; the classes are `routine`, `core`"
    );
}

#[test]
fn a_match_rule_needs_paths_and_a_class() {
    let e = errs(&with_risk(
        "  classes: [{ name: a }]\n  match:\n    - { class: a }\n    - { paths: [], class: a }\n    - { paths: [x] }\n    - { paths: [x], class: a, why: y }\n    - x\n",
    ));
    let at: Vec<&str> = e.iter().map(ConfigError::path).collect();
    assert_eq!(
        at,
        [
            "risk.match[0].paths",
            "risk.match[1].paths",
            "risk.match[2].class",
            "risk.match[3].why",
            "risk.match[4]",
        ]
    );
    assert_eq!(
        paths(&with_risk(
            "  classes: [{ name: a }]\n  match: { paths: [x] }\n"
        )),
        ["risk.match"]
    );
}

#[test]
fn protected_and_enforce_are_type_checked() {
    assert_eq!(
        paths(&with_risk(
            "  classes: [{ name: a }]\n  protected: deploy\n  enforce: sometimes\n"
        )),
        ["risk.protected", "risk.enforce"]
    );
}

#[test]
fn release_builtin_releases_only_the_workflows_pattern() {
    let c = ok(&with_risk(
        "  classes: [{ name: a }]\n  release_builtin: [\".github/workflows/**\", \".github/workflows/**\"]\n",
    ));
    assert_eq!(c.risk.unwrap().release_builtin, [crate::risk::RELEASABLE]);
    assert!(
        ok(&with_risk("  classes: [{ name: a }]\n"))
            .risk
            .unwrap()
            .release_builtin
            .is_empty()
    );
    for other in [
        ".garita/**",
        "**/*.[tT][lL][aA]",
        "**/*.[qQ][nN][tT]",
        ".github/**",
        ".github/workflows/*",
    ] {
        assert_eq!(
            paths(&with_risk(&format!(
                "  classes: [{{ name: a }}]\n  release_builtin: [\".github/workflows/**\", \"{other}\"]\n"
            ))),
            ["risk.release_builtin[1]"],
            "{other}"
        );
    }
    assert_eq!(
        paths(&with_risk(
            "  classes: [{ name: a }]\n  release_builtin: \".github/workflows/**\"\n"
        )),
        ["risk.release_builtin"]
    );
}

#[test]
fn a_config_may_declare_risk_unless_it_is_a_mapping_without_the_key() {
    assert!(!Config::may_declare_risk("schema_version: 1\n"));
    assert!(Config::may_declare_risk("schema_version: 1\nrisk: x\n"));
    assert!(Config::may_declare_risk(": not yaml: ["));
    assert!(Config::may_declare_risk("- a\n"));
}

fn with_doctor(levels: &str) -> String {
    format!("schema_version: 1\ndoctor:\n  levels:\n{levels}")
}

fn messages(yaml: &str) -> Vec<String> {
    errs(yaml).iter().map(ToString::to_string).collect()
}

#[test]
fn a_config_without_a_doctor_section_overrides_no_level() {
    assert!(ok("schema_version: 1\n").doctor.levels.is_empty());
}

#[test]
fn doctor_levels_sets_the_level_of_codeowners_drift() {
    for (word, level) in [
        ("info", Severity::Info),
        ("warning", Severity::Warning),
        ("error", Severity::Error),
    ] {
        let c = ok(&with_doctor(&format!("    codeowners-drift: {word}\n")));
        assert_eq!(c.doctor.level("doctor/codeowners-drift"), Some(level));
    }
}

#[test]
fn doctor_levels_refuses_a_level_that_is_not_info_warning_or_error() {
    let yaml = with_doctor("    codeowners-drift: fatal\n");
    assert_eq!(paths(&yaml), ["doctor.levels.codeowners-drift"]);
}

#[test]
fn doctor_levels_refuses_a_finding_whose_level_the_rfc_fixes() {
    for id in [
        "rulesets-unreadable",
        "branch-rewritable",
        "review-bypassable",
        "base-not-default",
        "merged-with-bypass",
    ] {
        let yaml = with_doctor(&format!("    {id}: info\n"));
        let found = messages(&yaml);
        let path = format!("doctor.levels.{id}");
        assert_eq!(found.len(), 1, "{found:?}");
        assert!(found[0].starts_with(&path), "{found:?}");
        assert!(found[0].contains("RFC-11"), "{found:?}");
    }
}

#[test]
fn doctor_levels_refuses_an_unknown_finding_id() {
    let found = messages(&with_doctor("    no-such-finding: info\n"));
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(
        found[0].starts_with("doctor.levels.no-such-finding: unknown"),
        "{found:?}"
    );
    assert!(found[0].contains("codeowners-drift"), "{found:?}");
}

#[test]
fn doctor_and_its_levels_reject_unknown_keys_and_wrong_types() {
    assert_eq!(
        paths("schema_version: 1\ndoctor:\n  other: 1\n"),
        ["doctor.other"]
    );
    assert_eq!(paths("schema_version: 1\ndoctor: x\n"), ["doctor"]);
    assert_eq!(
        paths("schema_version: 1\ndoctor:\n  levels: x\n"),
        ["doctor.levels"]
    );
}

#[test]
fn doctor_needs_person_app_names_the_app_that_posts_the_status() {
    let c = ok("schema_version: 1\ndoctor:\n  needs_person_app: 6220299\n");
    assert_eq!(c.doctor.needs_person_app, Some(6_220_299));
    assert_eq!(ok("schema_version: 1\n").doctor.needs_person_app, None);
    let both = ok(
        "schema_version: 1\ndoctor:\n  needs_person_app: 7\n  levels:\n    codeowners-drift: info\n",
    );
    assert_eq!(both.doctor.needs_person_app, Some(7));
    assert_eq!(
        both.doctor.level("doctor/codeowners-drift"),
        Some(Severity::Info)
    );
}

#[test]
fn doctor_needs_person_app_refuses_what_is_not_a_positive_whole_number() {
    for bad in ["0", "-5", "\"6220299\"", "1.5", "true", "[1]", "null"] {
        let yaml = format!("schema_version: 1\ndoctor:\n  needs_person_app: {bad}\n");
        assert_eq!(paths(&yaml), ["doctor.needs_person_app"], "{bad}");
    }
}

#[test]
fn doctor_still_rejects_an_unknown_key_beside_needs_person_app() {
    assert_eq!(
        paths("schema_version: 1\ndoctor:\n  needs_person_app: 7\n  needs_person_apps: 8\n"),
        ["doctor.needs_person_apps"]
    );
}

const STAGED: &str = "schema_version: 1
stages: [static, test]
budgets: { stages: skip }
checks:
  format:
    run: oxfmt --check {files}
    stage: static
  test:
    run: cargo test
    stage: test
  unplaced:
    run: x
";

fn invalid_at(yaml: &str) -> Vec<String> {
    errs(yaml)
        .into_iter()
        .map(|e| match e {
            ConfigError::Invalid { path, .. } => format!("invalid {path}"),
            ConfigError::Type { path, .. } => format!("type {path}"),
            other => format!("other {}", other.path()),
        })
        .collect()
}

#[test]
fn stages_stage_and_budgets_stages_parse() {
    let c = ok(STAGED);
    assert_eq!(c.stages, ["static", "test"]);
    assert_eq!(c.budgets.stages, StageBudget::Skip);
    let stage = |name: &str| c.stage_of(c.check(name).unwrap());
    assert_eq!(stage("format"), Some(0));
    assert_eq!(stage("test"), Some(1));
    assert_eq!(
        stage("unplaced"),
        Some(1),
        "a check without `stage` runs last"
    );
    let plain = ok(&with_check("    run: x\n"));
    assert!(plain.stages.is_empty());
    assert_eq!(plain.budgets.stages, StageBudget::Run);
    assert_eq!(plain.stage_of(plain.check("c").unwrap()), None);
}

#[test]
fn stages_is_a_non_empty_list_of_unique_non_blank_names() {
    assert_eq!(
        invalid_at("schema_version: 1\nstages: static\n"),
        ["type stages"]
    );
    assert_eq!(
        invalid_at("schema_version: 1\nstages: []\n"),
        ["invalid stages"]
    );
    assert_eq!(
        invalid_at("schema_version: 1\nstages: [a, b, a]\n"),
        ["invalid stages[2]"]
    );
    assert_eq!(
        invalid_at("schema_version: 1\nstages: [a, \" \"]\n"),
        ["invalid stages[1]"]
    );
    assert_eq!(
        invalid_at("schema_version: 1\nstages: [a, 3]\n"),
        ["type stages[1]"]
    );
}

#[test]
fn a_check_stage_names_a_declared_stage() {
    let yaml = "schema_version: 1\nstages: [static]\nchecks:\n  c:\n    run: x\n    stage: test\n";
    assert_eq!(invalid_at(yaml), ["invalid checks.c.stage"]);
    let message = errs(yaml)[0].to_string();
    assert!(message.contains("`static`"), "{message}");
    let yaml = "schema_version: 1\nstages: [static]\nchecks:\n  c:\n    run: x\n    stage: 3\n";
    assert_eq!(invalid_at(yaml), ["type checks.c.stage"]);
}

#[test]
fn a_stage_without_stages_is_an_error() {
    assert_eq!(
        invalid_at(&with_check("    run: x\n    stage: static\n")),
        ["invalid checks.c.stage"]
    );
}

#[test]
fn budgets_stages_is_run_or_skip_and_needs_stages() {
    assert_eq!(
        invalid_at("schema_version: 1\nbudgets: { stages: skip }\n"),
        ["invalid budgets.stages"]
    );
    assert_eq!(
        invalid_at("schema_version: 1\nstages: [a]\nbudgets: { stages: sometimes }\n"),
        ["type budgets.stages"]
    );
    ok("schema_version: 1\nstages: [a]\nbudgets: { stages: run }\n");
}

const ESCALATE_EXAMPLE: &str = r#"
schema_version: 1
risk:
  classes:
    - { name: routine,  approvals: 0 }
    - { name: standard, approvals: 0 }
    - { name: guarded,  approvals: 1 }
  default: standard
  match:
    - { paths: ["docs/**", "**/*.md"], class: routine }
    - { paths: ["src/**", "tests/**"], class: standard }
  escalate:
    - rule: test-weakening
      class: guarded
      tests: ["**/tests/**", "**/*_test.rs", "**/*.test.{ts,tsx,js}", "**/test_*.py"]
      expected: ["**/tests/contract/examples/**", "**/__snapshots__/**"]
      skip_markers: ['#\[cfg\(any\(\)\)\]']
      assertions: ['\bensure!\(']
"#;

fn with_escalate(entry: &str) -> String {
    format!(
        "schema_version: 1\nrisk:\n  classes: [{{ name: low }}, {{ name: high }}]\n  escalate:\n    - {entry}\n"
    )
}

#[test]
fn the_rfc7_escalation_parses_as_written() {
    let risk = ok(ESCALATE_EXAMPLE).risk.unwrap();
    assert_eq!(risk.escalate.len(), 1);
    let e = &risk.escalate[0];
    assert_eq!(e.rule, "test-weakening");
    assert_eq!(e.only, None);
    assert_eq!(e.class, 2);
    assert_eq!(e.settings.tests.len(), 4);
    assert_eq!(
        e.settings.expected,
        ["**/tests/contract/examples/**", "**/__snapshots__/**"]
    );
    assert_eq!(e.settings.skip_markers[0].as_str(), r"#\[cfg\(any\(\)\)\]");
    assert_eq!(e.settings.assertions[0].as_str(), r"\bensure!\(");
    assert_eq!(e.timeout, Duration::from_secs(30));
}

#[test]
fn an_escalation_may_name_one_rule_and_a_timeout() {
    let risk = ok(&with_escalate(
        "{ rule: test-weakening/skip-added, class: high, tests: [\"t/**\"], timeout: 5s }",
    ))
    .risk
    .unwrap();
    let e = &risk.escalate[0];
    assert_eq!(e.rule, "test-weakening/skip-added");
    assert_eq!(e.only, Some(crate::weakening::Rule::SkipAdded));
    assert_eq!(e.class, 1);
    assert_eq!(e.timeout, Duration::from_secs(5));
    assert!(e.settings.expected.is_empty());
}

#[test]
fn an_escalation_needs_a_pure_known_builtin_and_a_known_rule() {
    let e = errs(&with_escalate(
        "{ rule: clean-tree, class: high, tests: [\"t/**\"] }",
    ));
    assert_eq!(e[0].path(), "risk.escalate[0].rule");
    assert!(e[0].to_string().contains("pure"), "{e:?}");
    let e = errs(&with_escalate(
        "{ rule: tidy, class: high, tests: [\"t/**\"] }",
    ));
    assert_eq!(e[0].path(), "risk.escalate[0].rule");
    assert!(e[0].to_string().contains("test-weakening"), "{e:?}");
    let e = errs(&with_escalate(
        "{ rule: test-weakening/gone, class: high, tests: [\"t/**\"] }",
    ));
    assert_eq!(e[0].path(), "risk.escalate[0].rule");
    assert!(e[0].to_string().contains("skip-added"), "{e:?}");
}

#[test]
fn an_escalation_needs_a_rule_a_declared_class_and_tests() {
    assert_eq!(
        paths(&with_escalate("{ class: high, tests: [\"t/**\"] }")),
        ["risk.escalate[0].rule"]
    );
    assert_eq!(
        paths(&with_escalate(
            "{ rule: test-weakening, tests: [\"t/**\"] }"
        )),
        ["risk.escalate[0].class"]
    );
    assert_eq!(
        paths(&with_escalate(
            "{ rule: test-weakening, class: top, tests: [\"t/**\"] }"
        )),
        ["risk.escalate[0].class"]
    );
    assert_eq!(
        paths(&with_escalate("{ rule: test-weakening, class: high }")),
        ["risk.escalate[0].tests"]
    );
    assert_eq!(
        paths(&with_escalate(
            "{ rule: test-weakening, class: high, tests: [] }"
        )),
        ["risk.escalate[0].tests"]
    );
    assert_eq!(
        paths(&with_escalate(
            "{ rule: test-weakening, class: high, tests: [\"t/**\"], run: x }"
        )),
        ["risk.escalate[0].run"]
    );
    assert_eq!(
        paths(&with_escalate(
            "{ rule: test-weakening, class: high, tests: [\"t/**\"], timeout: 0s }"
        )),
        ["risk.escalate[0].timeout"]
    );
    assert_eq!(
        paths("schema_version: 1\nrisk:\n  classes: [{ name: a }]\n  escalate: x\n"),
        ["risk.escalate"]
    );
}

#[test]
fn a_pattern_that_does_not_compile_is_an_error_at_its_key() {
    let found = paths(&with_escalate(
        "{ rule: test-weakening, class: high, tests: [\"t/**\"], skip_markers: [ok, \"(\"], assertions: ['(a)\\1'] }",
    ));
    assert_eq!(
        found,
        [
            "risk.escalate[0].skip_markers[1]",
            "risk.escalate[0].assertions[0]"
        ]
    );
}

#[test]
fn a_test_weakening_check_takes_the_escalation_keys_but_timeout() {
    let c = ok(&with_check(
        "    builtin: test-weakening\n    tests: [\"tests/**\"]\n    expected: [\"golden/**\"]\n    skip_markers: [x]\n    assertions: [y]\n    min_severity: error\n    on: [ci]\n",
    ));
    let check = &c.checks[0];
    let CheckForm::Builtin {
        builtin,
        settings: Some(settings),
        ..
    } = &check.form
    else {
        panic!("{:?}", check.form);
    };
    assert_eq!(*builtin, Builtin::TestWeakening);
    assert_eq!(settings.tests, ["tests/**"]);
    assert_eq!(settings.expected, ["golden/**"]);
    assert_eq!(
        paths(&with_check("    builtin: test-weakening\n")),
        ["checks.c.tests"]
    );
    assert_eq!(
        paths(&with_check(
            "    builtin: test-weakening\n    tests: [a]\n    timeout: 5s\n"
        )),
        ["checks.c.timeout"]
    );
    assert_eq!(
        paths(&with_check(
            "    builtin: test-weakening\n    tests: [a]\n    assertions: [\"(\"]\n"
        )),
        ["checks.c.assertions[0]"]
    );
}

#[test]
fn only_test_weakening_takes_its_keys() {
    assert_eq!(
        paths(&with_check("    builtin: clean-tree\n    tests: [a]\n")),
        ["checks.c.tests"]
    );
    assert_eq!(
        paths(&with_check("    run: x\n    assertions: [a]\n")),
        ["checks.c.assertions"]
    );
}

const REGENERATED: &str =
    "    builtin: regenerated\n    generate: [sh, -c, \"cat in > out\"]\n    paths: [out]\n";

#[test]
fn a_regenerated_check_parses_with_its_own_keys() {
    let c = ok(&with_check(&format!(
        "{REGENERATED}    env: [CARGO_HOME]\n    kind: other\n    budget: {{ duration: 5s }}\n    on: [push, ci]\n    advisory: true\n    min_severity: warning\n"
    )));
    let check = &c.checks[0];
    assert!(
        matches!(
            check.form,
            CheckForm::Builtin {
                builtin: Builtin::Regenerated,
                ..
            }
        ),
        "{:?}",
        check.form
    );
    assert_eq!(Builtin::Regenerated.as_str(), "regenerated");
    assert!(!Builtin::Regenerated.is_pure());
    assert_eq!(check.on, [Trigger::Push, Trigger::Ci]);
}

#[test]
fn a_regenerated_check_takes_its_generator_as_a_string_split_without_a_shell() {
    let list = ok(&with_check(REGENERATED));
    let string = ok(&with_check(
        "    builtin: regenerated\n    generate: sh -c 'cat in > out'\n    paths: [out]\n",
    ));
    assert_eq!(list.checks[0].form, string.checks[0].form);
}

#[test]
fn a_regenerated_check_needs_a_generator_and_paths() {
    assert_eq!(
        paths(&with_check("    builtin: regenerated\n    paths: [out]\n")),
        ["checks.c.generate"]
    );
    assert_eq!(
        paths(&with_check("    builtin: regenerated\n    generate: [x]\n")),
        ["checks.c.paths"]
    );
    assert_eq!(
        paths(&with_check(
            "    builtin: regenerated\n    generate: [x]\n    paths: []\n"
        )),
        ["checks.c.paths"]
    );
    assert_eq!(
        paths(&with_check(
            "    builtin: regenerated\n    generate: ['']\n    paths: [out]\n"
        )),
        ["checks.c.generate[0]"]
    );
    for generate in [
        "[]",
        "\"\"",
        "\"x 'y\"",
        "[x, \"{files}\"]",
        "\"x {affected}\"",
    ] {
        assert_eq!(
            paths(&with_check(&format!(
                "    builtin: regenerated\n    generate: {generate}\n    paths: [out]\n"
            ))),
            ["checks.c.generate"],
            "{generate}"
        );
    }
}

#[test]
fn a_regenerated_check_rejects_an_env_entry_that_is_not_a_variable_name() {
    assert_eq!(
        paths(&with_check(&format!("{REGENERATED}    env: [\"\"]\n"))),
        ["checks.c.env[0]"]
    );
    for env in [
        "[\"A=B\"]",
        "[\"A\\0\"]",
        "A",
        "[GIT_DIR]",
        "[A, GIT_SSH_COMMAND]",
    ] {
        assert_eq!(
            paths(&with_check(&format!("{REGENERATED}    env: {env}\n"))),
            ["checks.c.env"],
            "{env}"
        );
    }
}

#[test]
fn only_a_regenerated_check_takes_generate_paths_and_env() {
    assert_eq!(
        paths(&with_check(
            "    run: x\n    generate: [x]\n    paths: [a]\n    env: [A]\n"
        )),
        ["checks.c.generate", "checks.c.paths", "checks.c.env"]
    );
    assert_eq!(
        paths(&with_check("    builtin: clean-tree\n    paths: [a]\n")),
        ["checks.c.paths"]
    );
    assert_eq!(
        paths(&with_check(
            "    builtin: test-weakening\n    tests: [a]\n    generate: [x]\n"
        )),
        ["checks.c.generate"]
    );
    assert_eq!(
        paths(&with_check("    native: urzua\n    env: [A]\n")),
        ["checks.c.env"]
    );
}

#[test]
fn a_regenerated_check_rejects_input_keys_and_the_test_weakening_keys() {
    assert_eq!(
        paths(&with_check(&format!(
            "{REGENERATED}    globs: [a]\n    cwd: x\n    tests: [a]\n"
        ))),
        ["checks.c.globs", "checks.c.cwd", "checks.c.tests"]
    );
}

#[test]
fn a_regenerated_check_cannot_escalate() {
    let found = errs(&with_escalate("{ rule: regenerated, class: high }"));
    let rule = found
        .iter()
        .find(|e| e.path() == "risk.escalate[0].rule")
        .unwrap_or_else(|| panic!("{found:?}"));
    assert!(
        rule.to_string()
            .contains("only a pure builtin may escalate, and `regenerated` runs a program"),
        "{rule}"
    );
}

#[test]
fn garitas_own_config_holds_the_contract_sums_check() {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../../.garita/config.yaml");
    let c = ok(&std::fs::read_to_string(path).unwrap());
    let check = c
        .check("contract-sums")
        .expect("contract-sums is configured");
    assert!(
        matches!(
            check.form,
            CheckForm::Builtin {
                builtin: Builtin::Regenerated,
                ..
            }
        ),
        "{:?}",
        check.form
    );
    assert_eq!(check.on, [Trigger::Push, Trigger::Ci]);
}

fn session_of(body: &str) -> Option<Duration> {
    ok(&with_check(body)).check("c").unwrap().session
}

#[test]
fn rfc_13_s2_urzua_runs_in_session_by_default_with_3s() {
    assert_eq!(
        session_of("    native: urzua\n"),
        Some(Duration::from_secs(3))
    );
    assert_eq!(session_of("    native: urzua\n    session: false\n"), None);
    assert_eq!(
        session_of("    native: urzua\n    session: true\n"),
        Some(Duration::from_secs(3))
    );
    assert_eq!(
        session_of("    native: urzua\n    session: { timeout: 800ms }\n"),
        Some(Duration::from_millis(800))
    );
    assert_eq!(session_of("    run: x\n"), None);
    assert_eq!(session_of("    run: x\n    session: false\n"), None);
}

#[test]
fn rfc_13_s2_session_on_a_check_with_via_is_a_configuration_error() {
    let at = |body: &str| invalid_at(&with_check(body));
    assert_eq!(
        at("    run: turbo test {affected}\n    via: turbo\n    kind: lint\n    session: true\n"),
        ["invalid checks.c.session"]
    );
    assert_eq!(
        at("    native: urzua\n    via: turbo\n    session: true\n"),
        ["invalid checks.c.via"],
        "a native check takes no `via`, which is the one error to fix"
    );
    assert_eq!(
        at("    native: urzua\n    via: turbo\n"),
        ["invalid checks.c.via"]
    );
}

#[test]
fn rfc_13_amends_session_needs_an_input_and_a_lint_format_or_records_kind() {
    let at = |body: &str| invalid_at(&with_check(body));
    for body in [
        "    run: oxlint {files}\n    parser: oxlint\n    session: true\n",
        "    run: x\n    kind: lint\n    session: { timeout: 1s }\n",
        "    builtin: clean-tree\n    session: true\n",
        "    native: other\n    session: true\n",
        "    native: urzua\n    kind: test\n    session: true\n",
    ] {
        assert_eq!(at(body), ["invalid checks.c.session"], "{body}");
    }
    for body in [
        "    native: urzua\n    session: yes\n",
        "    native: urzua\n    session: { timeout: soon }\n",
        "    native: urzua\n    session: { limit: 1s }\n",
    ] {
        assert!(!errs(&with_check(body)).is_empty(), "{body}");
    }
}
#[test]
fn a_glob_too_large_to_match_in_bounded_time_is_rejected() {
    let huge = "a".repeat(4097);
    assert_eq!(
        paths(&with_risk(&format!(
            "  classes: [{{ name: a }}]\n  protected: [ok, {huge}]\n"
        ))),
        ["risk.protected[1]"]
    );
}

#[test]
fn risk_people_lists_teams_and_organization_admins() {
    let risk = ok(&with_risk(
        "  classes: [{ name: only }]\n  people:\n    - { actor_type: Team, actor_id: 42 }\n    - { actor_type: OrganizationAdmin }\n    - { actor_type: OrganizationAdmin, actor_id: 1 }\n",
    ))
    .risk
    .unwrap();
    assert_eq!(
        risk.people,
        [
            Person::Team(42),
            Person::OrganizationAdmin,
            Person::OrganizationAdmin
        ]
    );
}

#[test]
fn risk_people_missing_or_empty_accepts_no_bypass() {
    let missing = ok(&with_risk("  classes: [{ name: only }]\n"))
        .risk
        .unwrap();
    assert!(missing.people.is_empty());
    let empty = ok(&with_risk("  classes: [{ name: only }]\n  people: []\n"))
        .risk
        .unwrap();
    assert!(empty.people.is_empty());
}

#[test]
fn risk_people_rejects_other_actor_types_and_shapes() {
    let e = errs(&with_risk(
        "  classes: [{ name: only }]\n  people:\n    - { actor_type: Integration, actor_id: 7 }\n    - { actor_type: RepositoryRole, actor_id: 5 }\n    - { actor_type: DeployKey }\n    - { actor_type: Team }\n    - { actor_type: Team, actor_id: 0 }\n    - { actor_type: Team, actor_id: x }\n    - { actor_type: OrganizationAdmin, actor_id: x }\n    - { actor_type: Team, actor_id: 3, login: x }\n    - Team\n",
    ));
    let at: Vec<&str> = e.iter().map(ConfigError::path).collect();
    assert_eq!(
        at,
        [
            "risk.people[0].actor_type",
            "risk.people[1].actor_type",
            "risk.people[2].actor_type",
            "risk.people[3].actor_id",
            "risk.people[4].actor_id",
            "risk.people[5].actor_id",
            "risk.people[6].actor_id",
            "risk.people[7].login",
            "risk.people[8]",
        ]
    );
    assert_eq!(
        paths(&with_risk("  classes: [{ name: only }]\n  people: Team\n")),
        ["risk.people"]
    );
}
