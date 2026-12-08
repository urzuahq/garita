use super::*;
use crate::adapter::Parser;

const DESCRIBE: &str = r#"{"name":"urzua","version":"0.4.17","contract_version":"1.0","system":0,
"unknown":{"a":1},"commands":[
{"name":"new","profile":"base","safe":false,"scopes":[],"metrics":[]},
{"name":"check","profile":"gate","kind":"records","safe":true,"scopes":["paths","base-ref"],"metrics":["files"]},
{"name":"audit","profile":"gate","safe":true,"scopes":["paths"],"metrics":[]}]}"#;

fn reader() -> Reader {
    Reader {
        tool: "urzua".to_string(),
        kind: Some(CheckKind::Records),
    }
}

fn parse(stdout: &str, exit: Option<i32>) -> Parsed {
    let output = ToolOutput {
        stdout,
        stderr: "",
        exit_code: exit,
    };
    Parser::Native(reader()).parse(&output, &ParseContext::default())
}

fn report(status: &str, blocking: bool, findings: &str, examined: &str) -> String {
    format!(
        r#"{{"status":"{status}","blocking":{blocking},"findings":[{findings}],"examined":{examined},
        "files_examined":3,"next_action":null,"next_action_reason":null,"next_action_inputs":[]}}"#
    )
}

#[test]
fn describe_is_read_with_unknown_keys_ignored() {
    let d = read_describe(DESCRIBE).unwrap();
    assert_eq!(d.name, "urzua");
    assert_eq!(d.version, "0.4.17");
    assert_eq!(d.contract_version, "1.0");
    assert_eq!(d.commands.len(), 3);
    assert_eq!(d.commands[1].kind, Some(CheckKind::Records));
    assert!(d.commands[1].accepts(SCOPE_BASE_REF));
    assert!(!d.commands[2].accepts(SCOPE_BASE_REF));
}

#[test]
fn a_describe_missing_a_key_or_not_json_is_refused_with_the_reason() {
    assert!(read_describe("usage: urzua <command>").is_err());
    let e = read_describe(r#"{"name":"t","version":"1","commands":[]}"#).unwrap_err();
    assert!(e.contains("contract_version"), "{e}");
    let e = read_describe(
        r#"{"name":"t","version":"1","contract_version":"1.0","commands":[{"name":"c"}]}"#,
    )
    .unwrap_err();
    assert!(e.contains("commands[0]"), "{e}");
}

#[test]
fn the_same_major_is_compatible_whatever_the_minor() {
    let mut d = read_describe(DESCRIBE).unwrap();
    for version in ["1.0", "1.1", "1.9"] {
        d.contract_version = version.to_string();
        assert_eq!(d.compatible(), Ok(()), "{version}");
    }
}

#[test]
fn a_different_major_is_refused_naming_both_versions() {
    let mut d = read_describe(DESCRIBE).unwrap();
    for version in ["2.0", "0.9"] {
        d.contract_version = version.to_string();
        let e = d.compatible().unwrap_err();
        assert!(e.contains(version) && e.contains(CONTRACT_VERSION), "{e}");
    }
    d.contract_version = "one".to_string();
    assert!(d.compatible().unwrap_err().contains("`one`"));
}

#[test]
fn the_gate_command_is_check_else_the_only_gate() {
    let mut d = read_describe(DESCRIBE).unwrap();
    assert_eq!(d.gate().unwrap().name, "check");
    d.commands.retain(|c| c.name != "check");
    assert_eq!(d.gate().unwrap().name, "audit");
    d.commands.push(DescribedCommand {
        name: "lint".to_string(),
        profile: "gate".to_string(),
        scopes: Vec::new(),
        kind: None,
        options: Vec::new(),
    });
    assert!(d.gate().unwrap_err().contains("`audit`, `lint`"));
    d.commands.retain(|c| c.profile != "gate");
    assert!(
        d.gate()
            .unwrap_err()
            .contains("no command in the gate profile")
    );
}

#[test]
fn scopes_are_passed_as_agent_cli_kit_rfc_3_says() {
    let d = read_describe(DESCRIBE).unwrap();
    let check = d.gate().unwrap();
    assert_eq!(
        argv("urzua", check, &Input::Default, None),
        ["urzua", "check"]
    );
    assert_eq!(
        argv("urzua", check, &Input::Base("origin/main".into()), None),
        ["urzua", "check", "--base", "origin/main"]
    );
    assert_eq!(
        argv(
            "/bin/urzua",
            check,
            &Input::Paths(vec!["docs/a.md".into(), "-b.md".into()]),
            None
        ),
        ["/bin/urzua", "check", "docs/a.md", "./-b.md"]
    );
}

const SESSION_DESCRIBE: &str = r#"{"name":"urzua","version":"0.4.17","contract_version":"1.0",
"config":[{"path":".urzua/config.yaml","format":"yaml"}],"commands":[
{"name":"check","profile":"gate","kind":"records","safe":true,"scopes":["paths","base-ref"],"metrics":["files"],
"args":[{"name":"--base","kind":"option"},{"name":"--stdin-path","kind":"option","type":"path"},
{"name":"paths","kind":"positional"},{"name":"--config","kind":"option","type":"path"}],
"stdin":{"format":"text"}}]}"#;

#[test]
fn rfc_13_amends_a_native_tool_declares_its_input_and_configuration_in_describe() {
    let d = read_describe(SESSION_DESCRIBE).unwrap();
    assert_eq!(d.config, [".urzua/config.yaml"]);
    let check = d.gate().unwrap();
    assert!(check.takes(STDIN_PATH));
    assert!(check.takes(CONFIG_OPTION));
    assert!(!check.takes("paths"), "a positional is not an option");
    let older = read_describe(DESCRIBE).unwrap();
    assert!(older.config.is_empty());
    assert!(!older.gate().unwrap().takes(STDIN_PATH));
}

const ACTORS_DESCRIBE: &str = r#"{"name":"urzua","version":"0.4.17","contract_version":"1.0",
"commands":[{"name":"check","profile":"gate","kind":"records","safe":true,"scopes":["paths","base-ref"],
"metrics":["files"],"args":[{"name":"--base","kind":"option"},{"name":"--actors","kind":"option","type":"path"},
{"name":"paths","kind":"positional"}]}]}"#;

#[test]
fn actors_are_forwarded_joined_on_a_base_run_to_a_command_that_declares_them() {
    let d = read_describe(ACTORS_DESCRIBE).unwrap();
    let check = d.gate().unwrap();
    let base = Input::Base("origin/main".into());
    assert!(forwards_actors(check, &base));
    assert_eq!(
        argv("urzua", check, &base, Some("/ci/actors.json")),
        [
            "urzua",
            "check",
            "--base",
            "origin/main",
            "--actors=/ci/actors.json"
        ]
    );
    assert_eq!(
        argv("urzua", check, &base, None),
        ["urzua", "check", "--base", "origin/main"]
    );
}

#[test]
fn actors_are_not_forwarded_on_paths_or_default_runs_or_to_a_command_without_the_option() {
    let d = read_describe(ACTORS_DESCRIBE).unwrap();
    let check = d.gate().unwrap();
    let actors = Some("/ci/actors.json");
    let paths = Input::Paths(vec!["docs/a.md".into()]);
    assert!(!forwards_actors(check, &paths));
    assert!(!forwards_actors(check, &Input::Default));
    assert_eq!(
        argv("urzua", check, &paths, actors),
        ["urzua", "check", "docs/a.md"]
    );
    assert_eq!(
        argv("urzua", check, &Input::Default, actors),
        ["urzua", "check"]
    );
    let older = read_describe(DESCRIBE).unwrap();
    let older = older.gate().unwrap();
    let base = Input::Base("origin/main".into());
    assert!(!forwards_actors(older, &base));
    assert_eq!(
        argv("urzua", older, &base, actors),
        ["urzua", "check", "--base", "origin/main"]
    );
    let session = read_describe(SESSION_DESCRIBE).unwrap();
    assert!(
        !stdin_argv("urzua", session.gate().unwrap(), None, "a.md")
            .iter()
            .any(|a| a.starts_with(ACTORS_OPTION))
    );
}

#[test]
fn rfc_13_s2_proposed_content_is_passed_as_one_stdin_path() {
    let d = read_describe(SESSION_DESCRIBE).unwrap();
    let check = d.gate().unwrap();
    assert_eq!(
        stdin_argv("urzua", check, None, "docs/a.md"),
        ["urzua", "check", "--stdin-path=docs/a.md"]
    );
    assert_eq!(
        stdin_argv("urzua", check, Some("/w/.urzua/config.yaml"), "-b.md"),
        [
            "urzua",
            "check",
            "--config=/w/.urzua/config.yaml",
            "--stdin-path=-b.md"
        ]
    );
}

#[test]
fn a_clean_report_is_clean_with_its_examined_counts() {
    let parsed = parse(&report("ok", false, "", r#"{"files":3}"#), Some(0));
    assert_eq!(parsed.outcome, Outcome::Clean);
    assert_eq!(parsed.examined, Examined::from([("files".into(), 3)]));
    assert_eq!(Parser::Native(reader()).kind(), CheckKind::Records);
}

#[test]
fn findings_keep_their_place_and_fix_and_take_the_tool_prefix() {
    let f = r#"{"rule":"header.required","severity":"error","file":"docs/a.md","line":3,
        "column":null,"message":"missing Status","fix_argv":["urzua","fix","docs/a.md"],"waived":null},
        {"rule":"x","severity":"info","message":"note","fix":"urzua fix 'b c.md'"}"#;
    let parsed = parse(
        &report("findings-present", true, f, r#"{"files":3}"#),
        Some(1),
    );
    assert_eq!(parsed.outcome, Outcome::Findings);
    let [first, second] = parsed.findings.as_slice() else {
        panic!("{parsed:#?}");
    };
    assert_eq!(first.rule, "urzua/header.required");
    assert_eq!(first.severity, Severity::Error);
    assert_eq!(first.file.as_deref(), Some("docs/a.md"));
    assert_eq!(first.line.map(|n| n.get()), Some(3));
    assert_eq!(first.column, None);
    assert_eq!(
        first.fix.as_deref(),
        Some(&["urzua".into(), "fix".into(), "docs/a.md".into()][..])
    );
    assert_eq!(second.severity, Severity::Info);
    assert_eq!(
        second.fix.as_deref(),
        Some(&["urzua".into(), "fix".into(), "b c.md".into()][..])
    );
}

#[test]
fn an_error_in_a_report_that_does_not_block_is_a_warning() {
    let f = r#"{"rule":"r","severity":"error","file":"a.md","message":"m","waived":"w.md"}"#;
    let parsed = parse(&report("ok", false, f, r#"{"files":1}"#), Some(0));
    assert_eq!(parsed.outcome, Outcome::Findings);
    assert_eq!(parsed.findings[0].severity, Severity::Warning);
}

#[test]
fn a_blocking_report_with_no_error_still_blocks() {
    let f = r#"{"rule":"r","severity":"warning","message":"m"}"#;
    let parsed = parse(
        &report("findings-present", true, f, r#"{"files":1}"#),
        Some(1),
    );
    let rules: Vec<&str> = parsed.findings.iter().map(|f| f.rule.as_str()).collect();
    assert_eq!(rules, ["urzua/r", "urzua/failed"]);
}

#[test]
fn counts_of_zero_are_a_run_over_nothing() {
    for examined in [r#"{"files":0}"#, "{}"] {
        let parsed = parse(&report("ok", false, "", examined), Some(0));
        assert_eq!(parsed.outcome, Outcome::Nothing, "{examined}");
    }
}

#[test]
fn exit_two_is_not_run_with_the_tools_error_and_kinds() {
    let out = r#"{"status":"not-run","error":"no config","error_kinds":["config","usage"],
        "next_action":null,"next_action_reason":null,"next_action_inputs":[]}"#;
    let Outcome::NotRun { reason } = parse(out, Some(2)).outcome else {
        panic!("not not-run");
    };
    assert_eq!(reason.message, "urzua could not run: no config");
    assert_eq!(reason.kinds, [ErrorKind::Usage, ErrorKind::Config]);
    let Outcome::NotRun { reason } = parse("panic", Some(2)).outcome else {
        panic!("not not-run");
    };
    assert_eq!(reason.kinds, [ErrorKind::Environment]);
    assert!(
        reason.message.contains("exited with code 2"),
        "{}",
        reason.message
    );
}

#[test]
fn a_kill_is_a_crash() {
    assert!(matches!(parse("", None).outcome, Outcome::Crashed { .. }));
}

#[test]
fn an_unreadable_report_is_a_crash_at_exit_zero_and_an_error_otherwise() {
    let unreadable = [
        "not json".to_string(),
        r#"{"status":"ok"}"#.to_string(),
        report(
            "ok",
            false,
            r#"{"rule":"r","severity":"fatal","message":"m"}"#,
            "{}",
        ),
        report(
            "ok",
            false,
            r#"{"rule":"r","severity":"info","message":"m","line":0}"#,
            "{}",
        ),
        report("ok", false, "", r#"{"files":-1}"#),
    ];
    for out in &unreadable {
        let parsed = parse(out, Some(0));
        assert!(
            matches!(&parsed.outcome, Outcome::Crashed { reason } if reason.contains("urzua exited 0")),
            "{out}: {parsed:#?}"
        );
    }
    for (out, exit) in [
        ("not json", 1),
        (&report("ok", false, "", "{}") as &str, 1),
        ("", 101),
    ] {
        let parsed = parse(out, Some(exit));
        assert_eq!(parsed.outcome, Outcome::Findings, "{out}");
        assert_eq!(parsed.findings[0].rule, "urzua/unrecognized-output");
        assert_eq!(parsed.findings[0].severity, Severity::Error);
    }
}

#[test]
fn a_report_that_blocks_at_exit_zero_still_blocks() {
    let f = r#"{"rule":"r","severity":"warning","message":"m"}"#;
    let parsed = parse(
        &report("findings-present", true, f, r#"{"files":1}"#),
        Some(0),
    );
    assert_eq!(parsed.outcome, Outcome::Findings);
    let rules: Vec<(&str, Severity)> = parsed
        .findings
        .iter()
        .map(|f| (f.rule.as_str(), f.severity))
        .collect();
    assert_eq!(
        rules,
        [
            ("urzua/r", Severity::Warning),
            ("urzua/exit-mismatch", Severity::Error)
        ]
    );
    let partial = r#"{"status":"findings-present","blocking":true}"#;
    let parsed = parse(partial, Some(0));
    assert_eq!(parsed.findings[0].rule, "urzua/exit-mismatch");
    assert_eq!(parsed.findings[0].severity, Severity::Error);
}

#[test]
fn a_not_run_report_at_exit_zero_is_not_run_and_at_exit_one_unrecognized() {
    let out = r#"{"status":"not-run","error":"no config","error_kinds":["config"]}"#;
    let Outcome::NotRun { reason } = parse(out, Some(0)).outcome else {
        panic!("exit 0 not not-run");
    };
    assert_eq!(reason.message, "urzua could not run: no config");
    assert_eq!(reason.kinds, [ErrorKind::Config]);
    let parsed = parse(out, Some(1));
    assert_eq!(parsed.outcome, Outcome::Findings);
    assert_eq!(parsed.findings[0].rule, "urzua/unrecognized-output");
    assert_eq!(parsed.findings[0].severity, Severity::Error);
}

#[test]
fn a_report_from_another_tool_is_unrecognized() {
    let out = report("ok", false, "", r#"{"files":1}"#).replacen(
        '{',
        r#"{"tool":{"name":"other","version":"1"},"#,
        1,
    );
    for exit in [0, 1] {
        let parsed = parse(&out, Some(exit));
        assert_eq!(
            parsed.findings[0].rule, "urzua/unrecognized-output",
            "{exit}"
        );
        assert_eq!(parsed.findings[0].severity, Severity::Error);
    }
    let same = report("ok", false, "", r#"{"files":1}"#).replacen(
        '{',
        r#"{"tool":{"name":"urzua","version":"1"},"#,
        1,
    );
    assert_eq!(parse(&same, Some(0)).outcome, Outcome::Clean);
}
