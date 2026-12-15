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
