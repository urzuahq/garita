use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use garita_core::judge::Raw;
use garita_core::report::{CheckStatus, RunStatus};
use garita_core::verdict::Kind;
use garita_io::engine::{self, CommitFiles, NativeRunner, SessionJob, SessionRunner};

use crate::judge::{CONFIG, Fixture, paths, rules, verdict};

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
            format!("arg=--config={}", shown(&root.join(".urzua/config.yaml"))),
            "arg=--stdin-path=docs/adr/ADR-1.md".to_string(),
        ]
    );
    assert_eq!(stdin, proposed);
    assert_eq!(config.as_deref(), Some(URZUA_CONFIG));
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
fn rfc_13_s2_urzua_runs_only_where_its_configuration_is_the_jobs_commits() {
    let f = fixture();
    let merge_base = f.main();
    f.git(&["switch", "-q", "main"]);
    f.write(
        ".urzua/config.yaml",
        &URZUA_CONFIG.replace("Accepted", "Final"),
    );
    f.commit("main changes urzua's configuration");
    let tip = f.main();
    f.git(&["switch", "-q", "feature"]);
    let fake = Fake::new(&f);
    let report = f.judge_by(&[("docs/adr/ADR-1.md", b"x")], fake.runner());
    let calls = fake.calls();
    assert_eq!(
        calls.len(),
        1,
        "only the merge base's run starts: {calls:?}"
    );
    assert_eq!(calls[0].2.as_deref(), Some(URZUA_CONFIG));
    let refused = &verdict(&report).reasons;
    let not_run = refused
        .iter()
        .find(|c| c.rule == "garita/check-not-run")
        .unwrap_or_else(|| panic!("{refused:?}"));
    assert!(not_run.message.contains(&tip), "{}", not_run.message);
    assert!(
        !not_run.message.contains(&merge_base),
        "{}",
        not_run.message
    );

    let f = fixture();
    let fake = Fake::new(&f);
    f.write(
        ".urzua/config.yaml",
        "schema_version: 2\nrecord_types: {}\n",
    );
    let report = f.judge_by(&[("docs/adr/ADR-1.md", b"x")], fake.runner());
    assert!(
        fake.calls().is_empty(),
        "a session-edited configuration is never read"
    );
    assert!(rules(&report).contains(&("garita/check-not-run", Some("docs/adr/ADR-1.md"))));
}

#[test]
fn rfc_13_s2_a_configuration_missing_at_the_commit_and_on_disk_still_pins_the_path() {
    let f = Fixture::new(CONFIG);
    let fake = Fake::new(&f);
    f.judge_by(&[("docs/adr/ADR-1.md", b"x")], fake.runner());
    let calls = fake.calls();
    assert_eq!(calls.len(), 1);
    assert!(
        calls[0].0.contains(&format!(
            "arg=--config={}",
            shown(&f.root().join(".urzua/config.yaml"))
        )),
        "urzua never looks for a configuration above the work tree: {calls:?}"
    );
}

#[test]
fn rfc_13_amends_a_tool_whose_gate_takes_no_stdin_path_is_not_run() {
    let f = fixture();
    let fake = Fake::new(&f);
    fake.describe(&describe("1.0", false));
    let report = f.judge_by(&[("docs/adr/ADR-1.md", b"x")], fake.runner());
    assert!(fake.calls().is_empty());
    assert!(rules(&report).contains(&("garita/check-not-run", Some("docs/adr/ADR-1.md"))));
}

#[test]
fn rfc_13_s2_a_configuration_that_cannot_be_passed_as_one_config_is_not_run() {
    let f = fixture();
    let fake = Fake::new(&f);
    fake.describe(
        &describe("1.0", true).replace(r#"{"name":"--config","kind":"option","type":"path"},"#, ""),
    );
    let report = f.judge_by(&[("docs/adr/ADR-1.md", b"x")], fake.runner());
    assert!(
        fake.calls().is_empty(),
        "urzua never discovers its configuration"
    );
    assert!(rules(&report).contains(&("garita/check-not-run", Some("docs/adr/ADR-1.md"))));
    fake.describe(&describe("1.0", true).replace(
        r#""config":[{"path":".urzua/config.yaml","format":"yaml"}]"#,
        r#""config":[{"path":".urzua/config.yaml"},{"path":".urzua/authority.yaml"}]"#,
    ));
    let fresh = fake.runner();
    let report = f.judge_by(&[("docs/adr/ADR-1.md", b"x")], fresh);
    assert!(fake.calls().is_empty());
    assert!(rules(&report).contains(&("garita/check-not-run", Some("docs/adr/ADR-1.md"))));
}

#[test]
fn rfc_13_s5_each_failure_of_the_real_runner_refuses() {
    let cases = [
        ("garita/check-missing", "missing"),
        ("garita/check-crashed", "crash"),
        ("garita/check-timeout", "sleep"),
        ("garita/check-unreadable", "garbage"),
        ("garita/check-not-run", "not-run"),
        ("garita/check-unknown", "unknown"),
        ("garita/check-unknown", "contract"),
    ];
    for (rule, mode) in cases {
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
        assert_eq!(report.status, RunStatus::Fail, "{mode}");
        assert!(
            rules(&report).contains(&(rule, Some("docs/adr/ADR-1.md"))),
            "{mode}: {:?}",
            rules(&report)
        );
        assert_eq!(report.checks[0].status, CheckStatus::NotRun, "{mode}");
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
    assert_eq!(report.verdict, None);
}

/// The native runner, keeping each job's handle on the repository's objects.
struct Keeping {
    inner: NativeRunner,
    kept: Mutex<Vec<(garita_core::ObjectId, CommitFiles)>>,
}

impl SessionRunner for Keeping {
    fn run(&self, job: &SessionJob) -> Raw {
        self.kept
            .lock()
            .unwrap()
            .push((job.commit.clone(), job.files.clone()));
        self.inner.run(job)
    }
}

fn keeping(fake: &Fake) -> Arc<Keeping> {
    Arc::new(Keeping {
        inner: NativeRunner::new().with_program("urzua", fake.program().to_str().unwrap()),
        kept: Mutex::new(Vec::new()),
    })
}

/// Every job's objects were dropped with the call, so their private git directory is gone,
/// even for a runner thread the call left behind.
fn released(runner: &Keeping) {
    let kept = runner.kept.lock().unwrap();
    assert!(!kept.is_empty());
    for (commit, files) in kept.iter() {
        let read = files.bytes(
            commit,
            ".urzua/config.yaml",
            Instant::now() + Duration::from_secs(1),
        );
        assert!(read.is_err(), "the objects outlived the call: {read:?}");
    }
}

#[test]
fn the_calls_private_git_directory_is_gone_when_urzua_times_out_or_outlives_the_ceiling() {
    let config = CONFIG.replace("    globs:", "    session: { timeout: 1s }\n    globs:");
    let f = Fixture::with_files(&config, &[(".urzua/config.yaml", URZUA_CONFIG)]);
    let fake = Fake::new(&f);
    fake.mode("sleep");
    let runner = keeping(&fake);
    let report = f.judge_by(&[("docs/adr/ADR-1.md", b"x")], runner.clone());
    assert!(rules(&report).contains(&("garita/check-timeout", Some("docs/adr/ADR-1.md"))));
    released(&runner);

    let f = fixture();
    let fake = Fake::new(&f);
    fake.mode("sleep");
    let runner = keeping(&fake);
    let mut request = f.request(&[("docs/adr/ADR-1.md", b"x")]);
    request.timeout = Duration::from_millis(1500);
    assert_eq!(
        engine::judge_with(&request, runner.clone()).status,
        RunStatus::NotRun
    );
    released(&runner);
}

/// A runner caught mid-read when the call answers: it holds the call's objects past the end.
#[derive(Default)]
struct Holding {
    held: Mutex<Vec<(garita_core::ObjectId, Arc<garita_io::git::Objects>, PathBuf)>>,
}

impl SessionRunner for Holding {
    fn run(&self, job: &SessionJob) -> Raw {
        if let Some(objects) = job.files.held() {
            let dir = objects.dir().to_path_buf();
            self.held
                .lock()
                .unwrap()
                .push((job.commit.clone(), objects, dir));
        }
        std::thread::sleep(Duration::from_secs(4));
        Raw::TimedOut
    }
}

#[test]
fn the_calls_private_git_directory_is_removed_even_while_a_reader_still_holds_it() {
    let timed_out = CONFIG.replace("    globs:", "    session: { timeout: 1s }\n    globs:");
    for (config, ceiling) in [(CONFIG.to_string(), true), (timed_out, false)] {
        let f = Fixture::with_files(&config, &[(".urzua/config.yaml", URZUA_CONFIG)]);
        let runner = Arc::new(Holding::default());
        let mut request = f.request(&[("docs/adr/ADR-1.md", b"x")]);
        if ceiling {
            request.timeout = Duration::from_millis(1500);
        }
        let report = engine::judge_with(&request, runner.clone());
        assert_eq!(report.status == RunStatus::NotRun, ceiling);
        let held = runner.held.lock().unwrap();
        assert!(!held.is_empty());
        for (commit, objects, dir) in held.iter() {
            assert!(!dir.exists(), "{} outlived the call", dir.display());
            let read = objects.bytes(
                commit,
                ".urzua/config.yaml",
                Instant::now() + Duration::from_secs(1),
            );
            assert!(
                read.is_err(),
                "a reader still in flight reads nothing: {read:?}"
            );
        }
    }
}

#[test]
fn the_calls_private_git_directory_is_gone_when_the_configuration_does_not_match() {
    let f = fixture();
    let fake = Fake::new(&f);
    f.write(
        ".urzua/config.yaml",
        "schema_version: 2\nrecord_types: {}\n",
    );
    let runner = keeping(&fake);
    let report = f.judge_by(&[("docs/adr/ADR-1.md", b"x")], runner.clone());
    assert!(rules(&report).contains(&("garita/check-not-run", Some("docs/adr/ADR-1.md"))));
    released(&runner);
}

/// The installed urzua, when it is one this runner speaks to: contract 1 and `--stdin-path`.
fn real_urzua() -> bool {
    let Ok(out) = Command::new("urzua").arg("describe").output() else {
        return false;
    };
    let Ok(d) = garita_core::native::read_describe(&String::from_utf8_lossy(&out.stdout)) else {
        return false;
    };
    let version: Vec<u64> = d
        .version
        .split('.')
        .map(|p| p.parse().unwrap_or(0))
        .collect();
    d.contract_version.starts_with("1.")
        && version >= vec![0, 4, 17]
        && d.gate()
            .is_ok_and(|g| g.takes(garita_core::native::STDIN_PATH))
}

#[test]
fn rfc_13_phase_1_the_installed_urzua_judges_the_proposed_bytes() {
    if !real_urzua() {
        eprintln!("skipped: no urzua >= 0.4.17 speaking contract 1 on PATH");
        return;
    }
    let f = fixture();
    let proposed = b"---\nStatus: Bogus\n---\n# ADR-1 x\n";
    let report = f.judge_by(
        &[("docs/adr/ADR-1.md", proposed)],
        Arc::new(NativeRunner::new()),
    );
    assert_eq!(
        rules(&report),
        [("garita/record-in-session", Some("docs/adr/ADR-1.md"))],
        "{:#?}",
        report.findings
    );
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
