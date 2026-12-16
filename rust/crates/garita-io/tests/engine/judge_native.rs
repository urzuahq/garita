use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::time::{Duration, Instant};

use garita_core::report::{CheckStatus, ErrorKind, RunStatus, Severity};
use garita_core::verdict::Kind;
use garita_io::engine::{self, NativeRunner, SessionRunner};

use crate::judge::{CONFIG, Fixture, about_runs, paths, rules, verdict};

const URZUA_CONFIG: &str = "schema_version: 2
record_types:
  adr:
    dir: docs/adr
    prefix: ADR
    required_fields: [Status]
    header_shape: yaml-frontmatter
    statuses:
      values: [Draft, Accepted]
rules:
  status.undeclared-value: warn
";

fn describe(contract: &str, stdin_path: bool) -> String {
    let stdin = if stdin_path {
        r#",{"name":"--stdin-path","kind":"option","type":"path"}"#
    } else {
        ""
    };
    format!(
        r#"{{"name":"urzua","version":"0.4.17","contract_version":"{contract}","system":0,
        "config":[{{"path":".urzua/config.yaml","format":"yaml"}}],"commands":[
        {{"name":"check","profile":"gate","kind":"records","safe":true,"scopes":["paths","base-ref"],
        "metrics":["files"],"args":[{{"name":"--config","kind":"option","type":"path"}}{stdin}]}}]}}"#
    )
}

/// urzua's documented `status.decider-group-needed` example, on the path asked.
const DECIDER: &str = r#"{"rule":"status.decider-group-needed","severity":"info","file":"docs/adr/ADR-1.md","line":null,"message":"docs/adr/ADR-1.md: Status moved from 'Draft' to 'Accepted'","detail":{"record":"ADR-1","field":"Status","from":"Draft","to":"Accepted","gate":"type adr to Accepted","group":"maintainers","logins":["alice","bob"],"authority_rev":"3f1c0d2e9b7a4c5d6e8f0a1b2c3d4e5f60718293"}}"#;

fn clean() -> &'static str {
    r#"{"status":"ok","blocking":false,"findings":[],"examined":{"files":1},"next_action":null,"next_action_reason":null,"next_action_inputs":[]}"#
}

/// A fake urzua outside the repository: it logs each call's working directory, arguments,
/// stdin and the configuration `--config` names, and answers as its `mode` file says.
struct Fake {
    dir: PathBuf,
}

impl Fake {
    fn new(f: &Fixture) -> Self {
        let dir = f.base.join("fake");
        fs::create_dir_all(dir.join("calls")).unwrap();
        let fake = Self { dir };
        fake.describe(&describe("1.0", true));
        fake.mode("clean");
        fs::write(fake.dir.join("clean.json"), clean()).unwrap();
        fs::write(
            fake.dir.join("unknown.json"),
            clean()
                .replace("\"blocking\":false", "\"blocking\":true")
                .replace(
                    "\"findings\":[]",
                    r#""findings":[{"rule":"r","severity":"fatal","file":"docs/adr/ADR-1.md","message":"m"}]"#,
                ),
        )
        .unwrap();
        fs::write(
            fake.dir.join("decider.json"),
            clean().replace("\"findings\":[]", &format!("\"findings\":[{DECIDER}]")),
        )
        .unwrap();
        let here = fake.dir.display();
        let script = format!(
            "#!/bin/sh\n\
             here='{here}'\n\
             if [ \"$1\" = describe ]; then echo x >> \"$here/describes\"; cat \"$here/describe.json\"; exit 0; fi\n\
             call=$(mktemp \"$here/calls/call.XXXXXX\")\n\
             {{ printf 'cwd=%s\\n' \"$PWD\"; for a in \"$@\"; do printf 'arg=%s\\n' \"$a\"; done; }} > \"$call.args\"\n\
             cat > \"$call.stdin\"\n\
             for a in \"$@\"; do case \"$a\" in --config=*) cp \"${{a#--config=}}\" \"$call.config\" 2>/dev/null;; esac; done\n\
             case \"$(cat \"$here/mode\")\" in\n\
             clean) cat \"$here/clean.json\"; exit 0;;\n\
             crash) kill -9 $$;;\n\
             sleep) exec sleep 10;;\n\
             garbage) echo oops; exit 0;;\n\
             not-run) echo '{{\"status\":\"not-run\",\"error\":\"cannot\"}}'; exit 2;;\n\
             unknown) cat \"$here/unknown.json\"; exit 1;;\n\
             decider) cat \"$here/decider.json\"; exit 0;;\n\
             judged) cat \"$here/judged.json\"; exit \"$(cat \"$here/judged.code\")\";;\n\
             esac\n\
             exit 9\n"
        );
        let program = fake.program();
        fs::write(&program, script).unwrap();
        fs::set_permissions(&program, fs::Permissions::from_mode(0o755)).unwrap();
        fake
    }

    fn program(&self) -> PathBuf {
        self.dir.join("urzua")
    }

    fn runner(&self) -> Arc<dyn SessionRunner> {
        Arc::new(NativeRunner::new().with_program("urzua", self.program().to_str().unwrap()))
    }

    fn mode(&self, mode: &str) {
        fs::write(self.dir.join("mode"), mode).unwrap();
    }

    fn describe(&self, text: &str) {
        fs::write(self.dir.join("describe.json"), text).unwrap();
    }

    fn describes(&self) -> usize {
        fs::read_to_string(self.dir.join("describes"))
            .map(|t| t.lines().count())
            .unwrap_or(0)
    }

    /// Each gate call: its arguments (the first line is `cwd=`), its stdin and the
    /// configuration it was pointed at.
    fn calls(&self) -> Vec<(Vec<String>, Vec<u8>, Option<String>)> {
        let mut calls: Vec<_> = fs::read_dir(self.dir.join("calls"))
            .unwrap()
            .map(|e| e.unwrap().path())
            .filter(|p| p.extension().is_some_and(|e| e == "args"))
            .map(|args| {
                let stem = args.with_extension("");
                let with = |ext: &str| PathBuf::from(format!("{}.{ext}", stem.display()));
                (
                    fs::read_to_string(&args)
                        .unwrap()
                        .lines()
                        .map(String::from)
                        .collect(),
                    fs::read(with("stdin")).unwrap_or_default(),
                    fs::read_to_string(with("config")).ok(),
                )
            })
            .collect();
        calls.sort();
        calls
    }
}

fn fixture() -> Fixture {
    Fixture::with_files(CONFIG, &[(".urzua/config.yaml", URZUA_CONFIG)])
}

fn shown(path: &Path) -> String {
    path.to_str().unwrap().to_string()
}

#[test]
fn rfc_13_s2_urzua_gets_the_proposed_bytes_on_stdin_with_their_path_at_the_root() {
    let f = fixture();
    let fake = Fake::new(&f);
    let proposed = b"---\nStatus: Accepted\n---\n\x00not on disk\n";
    let report = f.judge_by(&[("docs/adr/ADR-1.md", proposed)], fake.runner());
    let calls = fake.calls();
    assert_eq!(calls.len(), 1, "{calls:?}");
    let (args, stdin, config) = &calls[0];
    let root = f.root();
    assert_eq!(
        args,
        &[
            format!("cwd={}", shown(&root)),
            "arg=check".to_string(),
            "arg=--stdin-path=docs/adr/ADR-1.md".to_string(),
        ]
    );
    assert_eq!(stdin, proposed);
    assert_eq!(*config, None, "urzua finds its configuration itself");
    assert_eq!(report.checks[0].status, CheckStatus::Pass);
    assert_eq!(
        rules(&report),
        [("garita/record-in-session", Some("docs/adr/ADR-1.md"))]
    );
}

#[test]
fn rfc_2_s6_describe_is_read_once_per_call() {
    let f = fixture();
    let fake = Fake::new(&f);
    let asked: &[(&str, &[u8])] = &[
        ("docs/adr/ADR-1.md", b"a"),
        ("docs/adr/ADR-2.md", b"b"),
        ("docs/adr/ADR-3.md", b"c"),
    ];
    f.judge_by(asked, fake.runner());
    assert_eq!(fake.describes(), 1);
    let stdins: Vec<Vec<u8>> = fake.calls().into_iter().map(|c| c.1).collect();
    assert_eq!(stdins.len(), 3);
    for (_, content) in asked {
        assert!(stdins.contains(&content.to_vec()));
    }
}

#[test]
fn rfc_13_s2_urzua_runs_with_the_configuration_in_the_work_tree() {
    let f = fixture();
    let fake = Fake::new(&f);
    f.write(
        ".urzua/config.yaml",
        "schema_version: 2\nrecord_types: {}\n",
    );
    let report = f.judge_by(&[("docs/adr/ADR-1.md", b"x")], fake.runner());
    assert_eq!(fake.calls().len(), 1, "a session-edited configuration runs");
    assert_eq!(report.checks[0].status, CheckStatus::Pass);
    let more = describe("1.0", true).replace(
        r#""config":[{"path":".urzua/config.yaml","format":"yaml"}]"#,
        r#""config":[{"path":".urzua/config.yaml"},{"path":".urzua/authority.yaml"}]"#,
    );
    fake.describe(&more);
    let report = f.judge_by(&[("docs/adr/ADR-1.md", b"y")], fake.runner());
    assert_eq!(
        fake.calls().len(),
        2,
        "a tool with several configuration files runs"
    );
    assert_eq!(report.checks[0].status, CheckStatus::Pass);
}

#[test]
fn rfc_13_amends_a_tool_whose_gate_takes_no_stdin_path_is_not_run() {
    let f = fixture();
    let fake = Fake::new(&f);
    fake.describe(&describe("1.0", false));
    let report = f.judge_by(&[("docs/adr/ADR-1.md", b"x")], fake.runner());
    assert!(fake.calls().is_empty());
    assert_eq!(
        about_runs(&report),
        [(
            "check-not-run",
            Some("docs/adr/ADR-1.md"),
            Severity::Warning
        )]
    );
}

#[test]
fn rfc_13_s5_a_check_the_real_runner_cannot_run_is_a_warning_and_a_non_zero_exit_refuses() {
    let cases = [
        ("check-missing", "missing", Severity::Warning),
        ("check-crashed", "crash", Severity::Warning),
        ("check-timeout", "sleep", Severity::Warning),
        ("check-unreadable", "garbage", Severity::Warning),
        ("check-not-run", "not-run", Severity::Warning),
        ("check-unknown", "contract", Severity::Warning),
        ("check-unknown", "unknown", Severity::Error),
    ];
    for (rule, mode, severity) in cases {
        let config = CONFIG.replace("    globs:", "    session: { timeout: 300ms }\n    globs:");
        let f = Fixture::with_files(&config, &[(".urzua/config.yaml", URZUA_CONFIG)]);
        let fake = Fake::new(&f);
        fake.mode(mode);
        let runner = match mode {
            "missing" => Arc::new(
                NativeRunner::new().with_program("urzua", shown(&f.base.join("no/such/urzua"))),
            ) as Arc<dyn SessionRunner>,
            "contract" => {
                fake.describe(&describe("2.0", true));
                fake.runner()
            }
            _ => fake.runner(),
        };
        let started = Instant::now();
        let report = f.judge_by(&[("docs/adr/ADR-1.md", b"x")], runner);
        assert!(started.elapsed() < Duration::from_secs(3), "{mode}");
        assert_eq!(
            about_runs(&report),
            [(rule, Some("docs/adr/ADR-1.md"), severity)],
            "{mode}"
        );
        let cause = format!("garita/{rule}");
        let refuses = rules(&report).contains(&(&cause[..], Some("docs/adr/ADR-1.md")));
        assert_eq!(
            refuses,
            severity == Severity::Error,
            "{mode}: {:?}",
            rules(&report)
        );
        assert!(
            rules(&report).contains(&("garita/record-in-session", Some("docs/adr/ADR-1.md"))),
            "{mode}"
        );
        let status = if refuses {
            CheckStatus::Fail
        } else {
            CheckStatus::NotRun
        };
        assert_eq!(report.checks[0].status, status, "{mode}");
        assert_eq!(paths(&report)[0].verdict, Kind::Refuse);
    }
}

#[test]
fn rfc_13_s3_the_real_runner_stops_at_the_calls_ceiling_with_not_run() {
    let f = fixture();
    let fake = Fake::new(&f);
    fake.mode("sleep");
    let mut request = f.request(&[("docs/adr/ADR-1.md", b"x")]);
    request.timeout = Duration::from_millis(300);
    let started = Instant::now();
    let report = engine::judge_with(&request, fake.runner());
    assert!(started.elapsed() < Duration::from_secs(2));
    assert_eq!(report.status, RunStatus::NotRun);
    assert_eq!(report.error_kinds, Some(vec![ErrorKind::Environment]));
    assert_eq!(report.verdict, None);
}

fn at_version(f: &Fixture, version: &str) -> Fake {
    let fake = Fake::new(f);
    fake.describe(&describe("1.0", true).replace("\"0.4.17\"", &format!("\"{version}\"")));
    fake
}

#[test]
fn mile_14_an_urzua_that_reports_decider_groups_judges_a_record_edit() {
    let f = fixture();
    let fake = at_version(&f, "0.4.28");
    let report = f.judge_by(&[("docs/adr/ADR-1.md", b"x")], fake.runner());
    assert_eq!(rules(&report), []);
    assert_eq!(verdict(&report).kind, Kind::Allow);
}

#[test]
fn mile_14_a_gated_move_is_refused_naming_urzuas_decider_group() {
    let f = fixture();
    let fake = at_version(&f, "0.4.28");
    fake.mode("decider");
    let report = f.judge_by(&[("docs/adr/ADR-1.md", b"x")], fake.runner());
    let v = verdict(&report);
    assert_eq!(v.kind, Kind::Refuse);
    assert!(v.whom.is_empty() && v.why.is_empty());
    assert_eq!(
        rules(&report),
        [(
            "urzua/status.decider-group-needed",
            Some("docs/adr/ADR-1.md")
        )]
    );
    assert!(
        v.reasons[0].message.contains("`maintainers` (alice, bob)"),
        "{}",
        v.reasons[0].message
    );
    assert_eq!(report.checks[0].status, CheckStatus::Fail);
}

#[test]
fn mile_14_an_older_or_unreadable_urzua_version_keeps_records_refused_in_session() {
    for version in ["0.4.27", "0.4.28-rc.1", "latest"] {
        let f = fixture();
        let fake = at_version(&f, version);
        let report = f.judge_by(&[("docs/adr/ADR-1.md", b"x")], fake.runner());
        assert_eq!(
            rules(&report),
            [("garita/record-in-session", Some("docs/adr/ADR-1.md"))],
            "{version}"
        );
        fake.mode("decider");
        let report = f.judge_by(&[("docs/adr/ADR-1.md", b"x")], fake.runner());
        assert_eq!(
            rules(&report),
            [
                ("garita/record-in-session", Some("docs/adr/ADR-1.md")),
                (
                    "urzua/status.decider-group-needed",
                    Some("docs/adr/ADR-1.md")
                )
            ],
            "{version}"
        );
    }
}

/// The installed urzua's version, when it is one this runner speaks to: contract 1 and
/// `--stdin-path`.
fn real_urzua() -> Option<String> {
    let out = Command::new("urzua").arg("describe").output().ok()?;
    let d = garita_core::native::read_describe(&String::from_utf8_lossy(&out.stdout)).ok()?;
    let version: Vec<u64> = d
        .version
        .split('.')
        .map(|p| p.parse().unwrap_or(0))
        .collect();
    let speaks = d.contract_version.starts_with("1.")
        && version >= vec![0, 4, 17]
        && d.gate()
            .is_ok_and(|g| g.takes(garita_core::native::STDIN_PATH));
    speaks.then_some(d.version)
}

#[test]
fn rfc_13_phase_1_the_installed_urzua_judges_the_proposed_bytes() {
    let Some(version) = real_urzua() else {
        eprintln!("skipped: no urzua >= 0.4.17 speaking contract 1 on PATH");
        return;
    };
    let expected: &[(&str, Option<&str>)] =
        if garita_core::judge::reports_decider_group(Some(&version)) {
            &[]
        } else {
            &[("garita/record-in-session", Some("docs/adr/ADR-1.md"))]
        };
    let f = fixture();
    let proposed = b"---\nStatus: Bogus\n---\n# ADR-1 x\n";
    let report = f.judge_by(
        &[("docs/adr/ADR-1.md", proposed)],
        Arc::new(NativeRunner::new()),
    );
    assert_eq!(rules(&report), expected, "{:#?}", report.findings);
    assert_ne!(report.checks[0].status, CheckStatus::NotRun);
    assert!(
        report
            .findings
            .iter()
            .any(|x| x.rule == "urzua/status.undeclared-value"),
        "urzua read the proposed Status, not the file on disk: {:#?}",
        report.findings
    );
}

/// `cargo test --release -p garita-io --test engine -- --ignored --nocapture judge_bench`
#[test]
#[ignore = "a benchmark; run with --release"]
fn judge_bench_10_paths_p95_under_2s() {
    let f = Fixture::with_files(
        &CONFIG.replace("globs: [\"docs/adr/**\"]", "globs: [\"**\"]"),
        &[(".urzua/config.yaml", URZUA_CONFIG)],
    );
    let fake = Fake::new(&f);
    let names: Vec<String> = (0..10).map(|i| format!("docs/adr/ADR-{i}.md")).collect();
    let asked: Vec<(&str, &[u8])> = names
        .iter()
        .map(|n| (n.as_str(), &b"---\nStatus: Draft\n---\n"[..]))
        .collect();
    let mut times: Vec<Duration> = (0..20)
        .map(|_| {
            let start = Instant::now();
            let report = f.judge_by(&asked, fake.runner());
            let took = start.elapsed();
            assert_eq!(paths(&report).len(), 10);
            assert!(
                report.checks.iter().all(|c| c.status == CheckStatus::Pass),
                "{:?}",
                report.checks
            );
            took
        })
        .collect();
    times.sort();
    let p95 = times[times.len() * 95 / 100 - 1];
    eprintln!(
        "garita judge, 10 paths, the native runner with a fake urzua: p95 {p95:?}, max {:?}",
        times[times.len() - 1]
    );
    assert!(p95 < Duration::from_secs(2), "{p95:?}");
}

/// urzua 0.4.28's `describe`: `check` with `--stdin-path`, and `judge` in the gate profile
/// unless `judge` is false.
fn describe_judge(version: &str, judge: bool) -> String {
    let with = if judge {
        r#",{"name":"judge","profile":"gate","kind":"records","safe":true,"scopes":[],
        "metrics":["paths","records"],"args":[{"name":"--config","kind":"option","type":"path"}],
        "stdin":{"format":"json"}}]}"#
    } else {
        "]}"
    };
    let base = describe("1.0", true).replace("\"0.4.17\"", &format!("\"{version}\""));
    format!("{}{with}", base.trim_end().strip_suffix("]}").unwrap())
}

/// An `urzua judge` report with this `kind`, `reasons`, `why` and findings.
fn judge_report(kind: &str, reasons: &str, why: &str, findings: &str) -> String {
    format!(
        r#"{{"status":"ok","blocking":{},"findings":[{findings}],"examined":{{"paths":2,"records":2}},"notices":[],
        "verdict":{{"schema":1,"kind":"{kind}","bound":[],"base":null,"person":null,"whom":[{{"group":"maintainers","source":"urzua"}}],"why":[{why}],"reasons":[{reasons}]}},
        "harness_verdict":{{"verdict":"allow","path":"p","message":"","findings":[]}},"schema_version":1,
        "next_action":null,"next_action_argv":null,"next_action_reason":null,"next_action_inputs":[]}}"#,
        kind != "allow"
    )
}

const ACCEPTANCE: &str = r#"{"rule":"harness.acceptance","path":"docs/adr/ADR-1.md","message":"refused: a decider move"}"#;

const TWO: &[(&str, &[u8])] = &[
    ("docs/adr/ADR-1.md", b"---\nStatus: Accepted\n---\n"),
    ("docs/adr/ADR-2.md", b"\x00\xffbytes"),
];

impl Fake {
    fn judging(f: &Fixture) -> Self {
        let fake = Self::new(f);
        fake.describe(&describe_judge("0.4.28", true));
        fake.answer(&judge_report("allow", "", "", ""), 0);
        fake
    }

    /// `urzua judge` prints `stdout` and exits `code`.
    fn answer(&self, stdout: &str, code: i32) {
        fs::write(self.dir.join("judged.json"), stdout).unwrap();
        fs::write(self.dir.join("judged.code"), code.to_string()).unwrap();
        self.mode("judged");
    }
}

fn decode(text: &str) -> Vec<u8> {
    garita_core::query::decode_base64(text).unwrap()
}

#[test]
fn mile_15_urzua_judge_runs_once_with_every_path_the_base_commit_and_no_person() {
    let f = fixture();
    let fake = Fake::judging(&f);
    let report = f.judge_by(TWO, fake.runner());
    let calls = fake.calls();
    assert_eq!(calls.len(), 1, "{calls:?}");
    let (args, stdin, _) = &calls[0];
    assert_eq!(
        args,
        &[format!("cwd={}", shown(&f.root())), "arg=judge".to_string()]
    );
    let query: serde_json::Value = serde_json::from_slice(stdin).unwrap();
    let keys: Vec<&str> = query
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    assert_eq!(keys, ["base", "paths", "person", "query", "schema"]);
    assert_eq!(query["schema"], 1);
    assert_eq!(query["query"], "judge");
    let base = query["base"].as_str().unwrap();
    assert_eq!(base, f.main());
    assert!(base.len() == 40 && base.bytes().all(|b| b.is_ascii_hexdigit()));
    assert_eq!(query["person"], serde_json::Value::Null);
    let sent: Vec<(String, Vec<u8>)> = query["paths"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| {
            (
                p["path"].as_str().unwrap().to_string(),
                decode(p["content"].as_str().unwrap()),
            )
        })
        .collect();
    let asked: Vec<(String, Vec<u8>)> = TWO
        .iter()
        .map(|(p, c)| ((*p).to_string(), c.to_vec()))
        .collect();
    assert_eq!(sent, asked);
    assert_eq!(rules(&report), []);
    assert_eq!(verdict(&report).kind, Kind::Allow);
    assert_eq!(report.checks[0].status, CheckStatus::Pass);
}

#[test]
fn mile_15_the_base_is_the_fetched_target_refs_commit_not_the_ref_asked() {
    let f = fixture();
    let fake = Fake::judging(&f);
    f.git(&["update-ref", "refs/remotes/origin/main", "main"]);
    let mut request = f.request(TWO);
    request.base = "origin/main".to_string();
    request.offline = true;
    let report = engine::judge_with(&request, fake.runner());
    assert_ne!(report.status, RunStatus::NotRun, "{report:?}");
    let query: serde_json::Value = serde_json::from_slice(&fake.calls()[0].1).unwrap();
    assert_eq!(query["base"], f.main());
}

type Causes = Vec<(&'static str, Option<&'static str>)>;

#[test]
fn mile_15_urzuas_verdict_read_with_its_exit_code_decides_the_paths() {
    let decider = DECIDER;
    let why =
        r#"{"path":"docs/adr/ADR-2.md","check":"records","rule":"status.decider-group-needed"}"#;
    let one = |rule: &'static str| vec![(rule, Some("docs/adr/ADR-1.md"))];
    let cases: Vec<(&str, String, i32, Causes)> = vec![
        ("allow at 0", judge_report("allow", "", "", ""), 0, vec![]),
        (
            "allow at 0 with a decider finding",
            judge_report("allow", "", "", decider),
            0,
            one("urzua/status.decider-group-needed"),
        ),
        (
            "refuse at 1",
            judge_report("refuse", ACCEPTANCE, "", ""),
            1,
            one("urzua/harness.acceptance"),
        ),
        (
            "ask at 1",
            judge_report("ask", "", why, ""),
            1,
            vec![(
                "urzua/status.decider-group-needed",
                Some("docs/adr/ADR-2.md"),
            )],
        ),
        (
            "refuse at 0",
            judge_report("refuse", ACCEPTANCE, "", ""),
            0,
            one("urzua/harness.acceptance"),
        ),
        (
            "ask at 0",
            judge_report("ask", "", why, ""),
            0,
            vec![(
                "urzua/status.decider-group-needed",
                Some("docs/adr/ADR-2.md"),
            )],
        ),
    ];
    for (case, stdout, code, expected) in cases {
        let f = fixture();
        let fake = Fake::judging(&f);
        fake.answer(&stdout, code);
        let report = f.judge_by(TWO, fake.runner());
        assert_eq!(rules(&report), expected, "{case}");
        let v = verdict(&report);
        let kind = if expected.is_empty() {
            Kind::Allow
        } else {
            Kind::Refuse
        };
        assert_eq!(v.kind, kind, "{case}");
        assert!(v.whom.is_empty() && v.why.is_empty(), "{case}");
        assert_eq!(about_runs(&report), [], "{case}");
        assert_eq!(fake.calls().len(), 1, "{case}");
    }
}

#[test]
fn mile_15_a_run_that_cannot_be_read_whole_keeps_records_refused_in_session() {
    let record = |path: &'static str| ("garita/record-in-session", Some(path));
    let contract = judge_report("allow", "", "", "").replace(
        r#""schema_version":1"#,
        r#""schema_version":1,"tool":{"contract_version":"2.0"}"#,
    );
    let cases = [
        (
            "allow at 1",
            judge_report("allow", "", "", ""),
            1,
            "check-unreadable",
            Severity::Error,
        ),
        (
            "garbage at 1",
            "oops".to_string(),
            1,
            "check-unreadable",
            Severity::Error,
        ),
        (
            "maybe at 1",
            judge_report("maybe", "", "", ""),
            1,
            "check-unknown",
            Severity::Error,
        ),
        (
            "not-run",
            r#"{"status":"not-run"}"#.to_string(),
            2,
            "check-not-run",
            Severity::Warning,
        ),
        (
            "garbage at 0",
            "oops".to_string(),
            0,
            "check-unreadable",
            Severity::Warning,
        ),
        (
            "maybe at 0",
            judge_report("maybe", "", "", ""),
            0,
            "check-unknown",
            Severity::Warning,
        ),
        (
            "contract 2 at 0",
            contract,
            0,
            "check-unknown",
            Severity::Warning,
        ),
    ];
    for (case, stdout, code, rule, severity) in cases {
        let f = fixture();
        let fake = Fake::judging(&f);
        fake.answer(&stdout, code);
        let report = f.judge_by(TWO, fake.runner());
        assert_eq!(
            about_runs(&report),
            [
                (rule, Some("docs/adr/ADR-1.md"), severity),
                (rule, Some("docs/adr/ADR-2.md"), severity)
            ],
            "{case}"
        );
        let cause = format!("garita/{rule}");
        let mut expected = vec![record("docs/adr/ADR-1.md"), record("docs/adr/ADR-2.md")];
        if severity == Severity::Error {
            expected.push((&cause, Some("docs/adr/ADR-1.md")));
            expected.push((&cause, Some("docs/adr/ADR-2.md")));
        }
        assert_eq!(rules(&report), expected, "{case}");
        assert_eq!(verdict(&report).kind, Kind::Refuse, "{case}");
    }
}

#[test]
fn mile_15_an_older_urzua_or_one_without_judge_runs_check_stdin_path() {
    for (version, judge) in [("0.4.27", true), ("0.4.28", false)] {
        let f = fixture();
        let fake = Fake::new(&f);
        fake.describe(&describe_judge(version, judge));
        let report = f.judge_by(TWO, fake.runner());
        let mut args: Vec<Vec<String>> = fake.calls().into_iter().map(|c| c.0).collect();
        args.sort();
        let at_root = format!("cwd={}", shown(&f.root()));
        assert_eq!(
            args,
            [
                vec![
                    at_root.clone(),
                    "arg=check".to_string(),
                    "arg=--stdin-path=docs/adr/ADR-1.md".to_string()
                ],
                vec![
                    at_root,
                    "arg=check".to_string(),
                    "arg=--stdin-path=docs/adr/ADR-2.md".to_string()
                ],
            ],
            "{version} {judge}"
        );
        assert_ne!(report.status, RunStatus::NotRun);
    }
}

/// The urzua on `PATH`, when it runs `urzua judge`: 0.4.28 or later, listing `judge`.
fn real_urzua_judge() -> bool {
    let Ok(out) = Command::new("urzua").arg("describe").output() else {
        return false;
    };
    garita_core::native::read_describe(&String::from_utf8_lossy(&out.stdout))
        .is_ok_and(|d| garita_core::judge::runs_urzua_judge(&d))
}

const GATED_CONFIG: &str = "schema_version: 2
record_types:
  adr:
    dir: docs/adr
    prefix: ADR
    required_fields: [Status]
    header_shape: yaml-frontmatter
    statuses:
      values: [Proposed, Accepted]
authority:
  deciders:
    maintainers: {logins: [alice]}
  gates:
    - {type: adr, to: [Accepted], by: maintainers}
";

const PROPOSED: &str = "---\nStatus: Proposed\n---\n# ADR-1 x\n\nprose\n";

fn gated() -> Fixture {
    Fixture::with_files(
        CONFIG,
        &[
            (".urzua/config.yaml", GATED_CONFIG),
            ("docs/adr/ADR-1.md", PROPOSED),
        ],
    )
}

fn accepted() -> String {
    PROPOSED.replace("Proposed", "Accepted")
}

#[test]
fn mile_15_the_installed_urzua_judge_refuses_a_gated_move_and_allows_prose() {
    if !real_urzua_judge() {
        eprintln!("skipped: no urzua >= 0.4.28 listing `judge` on PATH");
        return;
    }
    let f = gated();
    let report = f.judge_by(
        &[("docs/adr/ADR-1.md", accepted().as_bytes())],
        Arc::new(NativeRunner::new()),
    );
    assert_eq!(
        rules(&report),
        [(
            "urzua/status.decider-group-needed",
            Some("docs/adr/ADR-1.md")
        )],
        "{:#?}",
        report.findings
    );
    assert_eq!(verdict(&report).kind, Kind::Refuse);
    let prose = PROPOSED.replace("prose", "prose, reworded");
    let report = f.judge_by(
        &[("docs/adr/ADR-1.md", prose.as_bytes())],
        Arc::new(NativeRunner::new()),
    );
    assert_eq!(rules(&report), [], "{:#?}", report.findings);
    assert_eq!(verdict(&report).kind, Kind::Allow);
    assert_eq!(report.checks[0].status, CheckStatus::Pass);
}

#[test]
fn mile_15_the_installed_urzua_judge_keeps_a_gate_removed_in_the_work_tree() {
    if !real_urzua_judge() {
        eprintln!("skipped: no urzua >= 0.4.28 listing `judge` on PATH");
        return;
    }
    let f = gated();
    let ungated = GATED_CONFIG.split("authority:").next().unwrap().to_string();
    f.write(".urzua/config.yaml", &ungated);
    let report = f.judge_by(
        &[("docs/adr/ADR-1.md", accepted().as_bytes())],
        Arc::new(NativeRunner::new()),
    );
    assert_eq!(
        rules(&report),
        [(
            "urzua/status.decider-group-needed",
            Some("docs/adr/ADR-1.md")
        )],
        "{:#?}",
        report.findings
    );
    assert_eq!(verdict(&report).kind, Kind::Refuse);
}

#[test]
fn mile_15_a_together_run_gives_each_cause_once() {
    let f = fixture();
    let fake = Fake::judging(&f);
    let reasons = format!(
        r#"{ACCEPTANCE},{{"rule":"harness.acceptance","path":"docs/adr/ADR-2.md","message":"refused too"}}"#
    );
    fake.answer(&judge_report("refuse", &reasons, "", DECIDER), 1);
    let report = f.judge_by(TWO, fake.runner());
    let decider = (
        "urzua/status.decider-group-needed",
        Some("docs/adr/ADR-1.md"),
    );
    assert_eq!(
        rules(&report),
        [
            decider,
            ("urzua/harness.acceptance", Some("docs/adr/ADR-1.md")),
            ("urzua/harness.acceptance", Some("docs/adr/ADR-2.md")),
        ]
    );
    fake.answer("oops", 1);
    let report = f.judge_by(TWO, fake.runner());
    assert_eq!(
        rules(&report),
        [
            ("garita/record-in-session", Some("docs/adr/ADR-1.md")),
            ("garita/record-in-session", Some("docs/adr/ADR-2.md")),
            ("garita/check-unreadable", Some("docs/adr/ADR-1.md")),
            ("garita/check-unreadable", Some("docs/adr/ADR-2.md")),
        ]
    );
}
