use std::fs;
use std::path::PathBuf;
use std::process::Command;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use garita_core::judge::{CALL_TIMEOUT, JudgePath, MAX_PATH_BYTES, Raw};
use garita_core::policy::Reason;
use garita_core::report::{CheckStatus, ErrorKind, Report, RunStatus, Severity};
use garita_core::verdict::{Kind, Verdict};
use garita_io::engine::{self, FlagInputs, JudgeRequest, SessionJob, SessionRunner};

pub(crate) const CONFIG: &str = "schema_version: 1
risk:
  classes:
    - { name: routine, approvals: 0 }
    - { name: guarded }
  default: routine
  protected: [\".urzua/**\"]
  match:
    - { paths: [\"src/**\"], class: guarded }
checks:
  records:
    native: urzua
    globs: [\"docs/adr/**\"]
";

const NO_CHECKS: &str = "schema_version: 1
risk:
  classes:
    - { name: routine, approvals: 0 }
    - { name: guarded }
  default: routine
  match:
    - { paths: [\"src/**\"], class: guarded }
";

fn clean(examined: u64) -> String {
    format!(
        r#"{{"status":"pass","blocking":false,"next_action":null,"next_action_reason":null,"next_action_inputs":[],"findings":[],"examined":{{"records":{examined}}}}}"#
    )
}

fn passes() -> Raw {
    Raw::Exited {
        code: 0,
        stdout: clean(1),
        version: None,
    }
}

type Answer = Box<dyn Fn(&SessionJob) -> Raw + Send + Sync>;

/// A runner that answers every job with `answer` and keeps what it was given.
struct Stub {
    answer: Answer,
    seen: Mutex<Vec<(String, String, Vec<u8>)>>,
}

impl Stub {
    fn new(answer: impl Fn(&SessionJob) -> Raw + Send + Sync + 'static) -> Arc<Self> {
        Arc::new(Self {
            answer: Box::new(answer),
            seen: Mutex::new(Vec::new()),
        })
    }

    fn paths(&self) -> Vec<String> {
        let mut paths: Vec<String> = self
            .seen
            .lock()
            .unwrap()
            .iter()
            .map(|(_, p, _)| p.clone())
            .collect();
        paths.sort();
        paths
    }
}

impl SessionRunner for Stub {
    fn run(&self, job: &SessionJob) -> Raw {
        self.seen.lock().unwrap().push((
            job.check.name.clone(),
            job.path.clone(),
            job.content.to_vec(),
        ));
        (self.answer)(job)
    }
}

pub(crate) struct Fixture {
    pub(crate) base: PathBuf,
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.base);
    }
}

impl Fixture {
    pub(crate) fn new(config: &str) -> Self {
        Self::with_files(config, &[])
    }

    pub(crate) fn with_files(config: &str, files: &[(&str, &str)]) -> Self {
        let base = std::env::temp_dir().join(format!("garita-judge-{}", ulid::Ulid::generate()));
        fs::create_dir_all(base.join("repo")).unwrap();
        let fixture = Self {
            base: fs::canonicalize(&base).unwrap(),
        };
        fixture.git(&["init", "-q", "-b", "main"]);
        fixture.write("docs/adr/ADR-1.md", "---\nStatus: Draft\n---\n");
        fixture.write("docs/guide.md", "a\n");
        fixture.write("src/a.rs", "a\n");
        fixture.write(".garita/config.yaml", config);
        for (path, content) in files {
            fixture.write(path, content);
        }
        fixture.commit("base");
        fixture.git(&["switch", "-q", "-c", "feature"]);
        fixture
    }

    pub(crate) fn root(&self) -> PathBuf {
        self.base.join("repo")
    }

    pub(crate) fn git(&self, args: &[&str]) -> String {
        let out = Command::new("git")
            .arg("-C")
            .arg(self.root())
            .args(["-c", "user.name=t", "-c", "user.email=t@example.com"])
            .args(args)
            .env("GIT_CEILING_DIRECTORIES", &self.base)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "git {args:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8(out.stdout).unwrap().trim().to_string()
    }

    pub(crate) fn write(&self, rel: &str, content: &str) {
        let path = self.root().join(rel);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, content).unwrap();
    }

    pub(crate) fn commit(&self, message: &str) {
        self.git(&["add", "-A"]);
        self.git(&["commit", "-q", "--allow-empty", "-m", message]);
    }

    pub(crate) fn main(&self) -> String {
        self.git(&["rev-parse", "main"])
    }

    pub(crate) fn request(&self, paths: &[(&str, &[u8])]) -> JudgeRequest {
        JudgeRequest {
            work_tree: Some(self.root()),
            base: self.main(),
            offline: false,
            person: None,
            paths: paths
                .iter()
                .map(|(p, c)| ((*p).to_string(), c.to_vec()))
                .collect(),
            timeout: CALL_TIMEOUT,
        }
    }

    fn judge(&self, paths: &[(&str, &[u8])], runner: Arc<Stub>) -> Report {
        engine::judge_with(&self.request(paths), runner)
    }

    pub(crate) fn judge_by(
        &self,
        paths: &[(&str, &[u8])],
        runner: Arc<dyn SessionRunner>,
    ) -> Report {
        engine::judge_with(&self.request(paths), runner)
    }
}

pub(crate) fn verdict(report: &Report) -> &Verdict {
    assert_ne!(report.status, RunStatus::NotRun, "{report:?}");
    report
        .verdict
        .as_ref()
        .expect("a judge report carries a verdict")
}

pub(crate) fn paths(report: &Report) -> &[JudgePath] {
    &report.judge.as_ref().unwrap().paths
}

pub(crate) fn rules(report: &Report) -> Vec<(&str, Option<&str>)> {
    verdict(report)
        .reasons
        .iter()
        .map(|c| (c.rule.as_str(), c.path.as_deref()))
        .collect()
}

/// garita's findings about a check's run, as (rule, file, severity).
pub(crate) fn about_runs(report: &Report) -> Vec<(&str, Option<&str>, Severity)> {
    report
        .findings
        .iter()
        .filter(|f| f.rule.starts_with("check-"))
        .map(|f| (f.rule.as_str(), f.file.as_deref(), f.severity))
        .collect()
}

fn sha256(bytes: &[u8]) -> String {
    use sha2::Digest;
    format!("{:x}", sha2::Sha256::digest(bytes))
}

#[test]
fn rfc_13_s1_the_answer_carries_the_verdict_bound_and_each_paths_kind() {
    let f = Fixture::new(CONFIG);
    let stub = Stub::new(|_| passes());
    let report = f.judge(
        &[("docs/guide.md", b"new\n"), ("src/a.rs", b"fn a() {}\n")],
        stub.clone(),
    );
    let v = verdict(&report);
    assert_eq!(v.kind, Kind::Refuse);
    assert!(v.well_formed());
    assert_eq!(v.base, f.main());
    assert_eq!(v.person, None);
    assert!(v.whom.is_empty() && v.why.is_empty());
    assert_eq!(rules(&report), [("garita/needs-person", Some("src/a.rs"))]);
    assert_eq!(
        v.bound
            .iter()
            .map(|b| (b.path.as_str(), b.sha256.clone()))
            .collect::<Vec<_>>(),
        [
            ("docs/guide.md", sha256(b"new\n")),
            ("src/a.rs", sha256(b"fn a() {}\n"))
        ]
    );
    assert_eq!(
        paths(&report)
            .iter()
            .map(|p| (p.path.as_str(), p.kind, p.reason, p.verdict))
            .collect::<Vec<_>>(),
        [
            (
                "docs/guide.md",
                Kind::Allow,
                Reason::NoPersonNeeded,
                Kind::Allow
            ),
            ("src/a.rs", Kind::Refuse, Reason::NeedsPerson, Kind::Refuse)
        ]
    );
    assert_eq!(report.judge.as_ref().unwrap().tip, f.main());
    assert!(report.blocking);
    assert_eq!(report.exit_code(), 1);
    assert_eq!(report.examined.get("paths"), Some(&2));
    assert!(
        stub.paths().is_empty(),
        "no path is a record, so urzua never ran"
    );

    let report = f.judge(&[("docs/guide.md", b"new\n")], Stub::new(|_| passes()));
    let v = verdict(&report);
    assert_eq!(v.kind, Kind::Allow);
    assert!(v.reasons.is_empty() && v.well_formed());
    assert_eq!(report.exit_code(), 0);
    assert!(!report.blocking);
}

#[test]
fn rfc_13_s1_a_path_rows_1_to_3_refuse_is_given_to_no_check_while_the_others_still_run() {
    let config = CONFIG.replace("globs: [\"docs/adr/**\"]", "globs: [\"**\"]");
    let f = Fixture::new(&config);
    let stub = Stub::new(|_| passes());
    let report = f.judge(
        &[
            (".git/config", b"x"),
            ("docs/./guide.md", b"x"),
            ("docs/guide.md", b"x"),
            ("src/a.rs", b"x"),
        ],
        stub.clone(),
    );
    assert_eq!(stub.paths(), ["docs/guide.md", "src/a.rs"]);
    assert_eq!(verdict(&report).kind, Kind::Refuse);
    let reasons = rules(&report);
    assert!(reasons.contains(&("garita/git-dir", Some(".git/config"))));
    assert!(reasons.contains(&("garita/not-canonical", Some("docs/./guide.md"))));
    assert!(reasons.contains(&("garita/needs-person", Some("src/a.rs"))));
    assert_eq!(
        report
            .checks
            .iter()
            .map(|c| (c.name.as_str(), c.examined.get("paths").copied()))
            .collect::<Vec<_>>(),
        [("records", Some(2))]
    );
}

#[test]
fn rfc_13_phase_1_a_record_urzua_owns_is_refused_and_urzua_still_runs_on_it() {
    let f = Fixture::new(CONFIG);
    let stub = Stub::new(|_| passes());
    let proposed = b"---\nStatus: Accepted\n---\n";
    let report = f.judge(
        &[("docs/adr/ADR-1.md", proposed), ("docs/guide.md", b"x")],
        stub.clone(),
    );
    assert_eq!(
        rules(&report),
        [("garita/record-in-session", Some("docs/adr/ADR-1.md"))]
    );
    assert_eq!(stub.paths(), ["docs/adr/ADR-1.md"]);
    let seen = stub.seen.lock().unwrap();
    assert_eq!(
        seen[0].2, proposed,
        "urzua is given the proposed bytes, not the file on disk"
    );
    assert_eq!(
        paths(&report).iter().map(|p| p.verdict).collect::<Vec<_>>(),
        [Kind::Refuse, Kind::Allow]
    );
}

#[test]
fn rfc_13_s2_urzua_runs_without_rfc_12_refusing_writes_to_its_configuration() {
    let f = Fixture::new(&CONFIG.replace("  protected: [\".urzua/**\"]\n", ""));
    let report = f.judge(&[("docs/guide.md", b"x")], Stub::new(|_| passes()));
    assert!(rules(&report).is_empty(), "{:?}", rules(&report));
    assert_eq!(verdict(&report).kind, Kind::Allow);
}

#[test]
fn rfc_13_s2_a_session_that_edits_the_work_trees_garita_configuration_changes_no_verdict() {
    let f = Fixture::new(CONFIG);
    let asked: &[(&str, &[u8])] = &[("docs/adr/ADR-1.md", b"x"), ("docs/guide.md", b"y")];
    let before = f.judge(asked, Stub::new(|_| passes()));
    f.write(".garita/config.yaml", NO_CHECKS);
    let stub = Stub::new(|_| passes());
    let after = f.judge(asked, stub.clone());
    assert_eq!(verdict(&before), verdict(&after));
    assert_eq!(stub.paths(), ["docs/adr/ADR-1.md"]);
    f.write(
        ".garita/config.yaml",
        &CONFIG.replace("    globs:", "    session: false\n    globs:"),
    );
    f.commit("feature turns urzua off on HEAD");
    let head = f.judge(asked, Stub::new(|_| passes()));
    assert_eq!(verdict(&before), verdict(&head));
}

#[test]
fn rfc_13_s2_the_session_checks_come_from_the_target_ref_alone() {
    let f = Fixture::new(CONFIG);
    let policy = CONFIG.split("checks:").next().unwrap();
    f.git(&["switch", "-q", "main"]);
    f.write(".garita/config.yaml", policy);
    f.commit("main drops urzua");
    f.git(&["switch", "-q", "feature"]);
    let stub = Stub::new(|_| passes());
    let report = f.judge(&[("docs/adr/ADR-1.md", b"x")], stub.clone());
    assert!(
        stub.paths().is_empty(),
        "the branch's definition never runs"
    );
    assert_eq!(verdict(&report).kind, Kind::Allow);
    assert!(report.checks.is_empty());

    f.git(&["switch", "-q", "main"]);
    let wide = CONFIG.replace("globs: [\"docs/adr/**\"]", "globs: [\"docs/**\"]");
    f.write(".garita/config.yaml", &wide);
    f.commit("main runs urzua on every doc");
    f.git(&["switch", "-q", "feature"]);
    let stub = Stub::new(|_| passes());
    f.judge(&[("docs/guide.md", b"x")], stub.clone());
    assert_eq!(stub.paths(), ["docs/guide.md"]);
}

#[test]
fn rfc_12_s1_a_configuration_error_at_the_target_ref_refuses_every_path() {
    let f = Fixture::new(CONFIG);
    f.git(&["switch", "-q", "main"]);
    f.write(
        ".garita/config.yaml",
        &format!("{CONFIG}  lint:\n    run: turbo lint {{affected}}\n    via: turbo\n    kind: lint\n    session: true\n"),
    );
    f.commit("main marks a via check");
    f.git(&["switch", "-q", "feature"]);
    let stub = Stub::new(|_| passes());
    let report = f.judge(&[("docs/guide.md", b"x")], stub.clone());
    assert_eq!(
        rules(&report),
        [("garita/unreadable", Some("docs/guide.md"))]
    );
    assert!(stub.paths().is_empty());
}

#[test]
fn rfc_13_s5_a_policy_that_cannot_be_read_runs_no_check_and_allows_with_a_warning() {
    let f = Fixture::new(CONFIG);
    let blob = f.git(&["rev-parse", "main:.garita/config.yaml"]);
    fs::remove_file(
        f.root()
            .join(".git/objects")
            .join(&blob[..2])
            .join(&blob[2..]),
    )
    .unwrap();
    let stub = Stub::new(|_| passes());
    let report = f.judge(&[("docs/adr/ADR-1.md", b"x")], stub.clone());
    assert!(stub.paths().is_empty());
    assert_eq!(verdict(&report).kind, Kind::Allow);
    assert_eq!(paths(&report)[0].reason, Reason::NotRead);
    for rule in ["policy-not-read", "checks-not-read"] {
        let found = report.findings.iter().find(|f| f.rule == rule);
        assert_eq!(found.map(|f| f.severity), Some(Severity::Warning), "{rule}");
    }
}

#[test]
fn offline_the_judge_reads_the_last_fetch_with_an_info_finding() {
    let f = Fixture::new(NO_CHECKS);
    f.git(&["update-ref", "refs/remotes/origin/main", &f.main()]);
    let mut request = f.request(&[("docs/guide.md", b"x")]);
    request.base = "origin/main".into();
    request.offline = true;
    let report = engine::judge_with(&request, Stub::new(|_| passes()));
    assert_eq!(verdict(&report).kind, Kind::Allow);
    assert_eq!(verdict(&report).base, f.main());
    let stale = report.findings.iter().find(|f| f.rule == "policy-stale");
    assert_eq!(stale.map(|f| f.severity), Some(Severity::Info));
}

#[test]
fn rfc_13_s1_bad_input_refuses_every_path() {
    let f = Fixture::new(NO_CHECKS);
    let big = vec![b'a'; MAX_PATH_BYTES as usize + 1];
    let report = f.judge(
        &[("docs/guide.md", &big), ("docs/b.md", b"x")],
        Stub::new(|_| passes()),
    );
    assert_eq!(rules(&report), [("garita/bad-input", None)]);
    assert!(paths(&report).iter().all(|p| p.verdict == Kind::Refuse));
    let most = vec![b'a'; MAX_PATH_BYTES as usize];
    let eleven: Vec<String> = (0..11).map(|i| format!("docs/p{i}.md")).collect();
    let asked: Vec<(&str, &[u8])> = eleven
        .iter()
        .map(|p| (p.as_str(), most.as_slice()))
        .collect();
    let report = f.judge(&asked, Stub::new(|_| passes()));
    assert_eq!(rules(&report), [("garita/bad-input", None)]);
    let ten: Vec<(&str, &[u8])> = asked[..10].to_vec();
    assert_eq!(
        verdict(&f.judge(&ten, Stub::new(|_| passes()))).kind,
        Kind::Allow
    );
}

fn document(f: &Fixture, paths: &str) -> String {
    format!(
        r#"{{"schema":1,"query":"judge","base":"{}","person":null,"paths":{paths}}}"#,
        f.main()
    )
}

fn from_stdin(f: &Fixture, text: &str) -> Report {
    let flags = FlagInputs {
        work_tree: Some(f.root()),
        offline: false,
    };
    engine::judge_document_with(
        std::io::Cursor::new(text.as_bytes().to_vec()),
        flags,
        Stub::new(|_| passes()),
    )
}

fn usage_error(report: &Report) {
    assert_eq!(report.status, RunStatus::NotRun, "{report:?}");
    assert_eq!(report.error_kinds.as_deref(), Some(&[ErrorKind::Usage][..]));
    assert_eq!(report.verdict, None);
}

#[test]
fn rfc_7_s3_the_judge_query_on_stdin_answers_as_the_request_does() {
    let f = Fixture::new(NO_CHECKS);
    let report = from_stdin(
        &f,
        &document(&f, r#"[{"path":"docs/guide.md","content":"bmV3Cg=="}]"#),
    );
    let v = verdict(&report);
    assert_eq!(v.kind, Kind::Allow);
    assert_eq!(v.bound[0].sha256, sha256(b"new\n"));
}

#[test]
fn rfc_7_s3_a_path_given_twice_or_without_content_is_not_run() {
    let f = Fixture::new(NO_CHECKS);
    usage_error(&from_stdin(
        &f,
        &document(
            &f,
            r#"[{"path":"a","content":""},{"path":"a","content":""}]"#,
        ),
    ));
    usage_error(&from_stdin(&f, &document(&f, r#"[{"path":"a"}]"#)));
    usage_error(&from_stdin(
        &f,
        &document(&f, r#"[{"path":"a"}]"#).replace("\"judge\"", "\"policy\""),
    ));
}

#[test]
fn rfc_13_s2_nothing_is_quiet_in_session_and_quiet_is_a_warning() {
    let f = Fixture::new(CONFIG);
    let quiet = Stub::new(|_| Raw::Exited {
        code: 0,
        stdout: clean(0),
        version: None,
    });
    let report = f.judge(&[("docs/adr/ADR-1.md", b"x")], quiet);
    assert_eq!(
        about_runs(&report),
        [("check-quiet", Some("docs/adr/ADR-1.md"), Severity::Warning)]
    );
    assert_eq!(rules(&report), [RECORD]);
}

#[test]
fn rfc_13_s5_a_quiet_or_unknown_run_at_exit_0_still_refuses_on_the_errors_it_reported() {
    let f = Fixture::new(CONFIG);
    let error = r#"{"rule":"e","severity":"error","file":"docs/adr/ADR-1.md","message":"m"}"#;
    let unknown = r#"{"rule":"r","severity":"fatal","message":"m"}"#;
    for (findings, examined, rule) in [
        (error.to_string(), 0, "check-quiet"),
        (format!("{unknown},{error}"), 1, "check-unknown"),
    ] {
        let stdout =
            clean(examined).replace("\"findings\":[]", &format!("\"findings\":[{findings}]"));
        let report = f.judge(
            &[("docs/adr/ADR-1.md", b"x")],
            once(Raw::Exited {
                code: 0,
                stdout,
                version: None,
            }),
        );
        assert_eq!(
            rules(&report),
            [RECORD, ("urzua/e", Some("docs/adr/ADR-1.md"))],
            "{rule}"
        );
        assert_eq!(
            about_runs(&report),
            [(rule, Some("docs/adr/ADR-1.md"), Severity::Warning)]
        );
        assert_eq!(report.checks[0].status, CheckStatus::Fail, "{rule}");
    }
}

const RECORD: (&str, Option<&str>) = ("garita/record-in-session", Some("docs/adr/ADR-1.md"));

fn once(raw: Raw) -> Arc<Stub> {
    let raw = Mutex::new(Some(raw));
    Stub::new(move |_| raw.lock().unwrap().take().unwrap())
}

#[test]
fn rfc_13_s5_a_check_that_cannot_run_allows_with_a_warning() {
    let f = Fixture::new(CONFIG);
    let unknown = clean(1).replace(
        "\"findings\":[]",
        r#""findings":[{"rule":"r","severity":"fatal","message":"m"}]"#,
    );
    let cases: Vec<(&str, Raw)> = vec![
        ("check-missing", Raw::Missing("styler: not found".into())),
        (
            "check-crashed",
            Raw::Killed("was killed by signal 9".into()),
        ),
        ("check-timeout", Raw::TimedOut),
        (
            "check-unreadable",
            Raw::Exited {
                code: 0,
                stdout: "oops".into(),
                version: None,
            },
        ),
        (
            "check-not-run",
            Raw::Exited {
                code: 2,
                stdout: clean(1),
                version: None,
            },
        ),
        (
            "check-unknown",
            Raw::Exited {
                code: 0,
                stdout: unknown,
                version: None,
            },
        ),
    ];
    for (rule, raw) in cases {
        let report = f.judge(&[("docs/adr/ADR-1.md", b"x")], once(raw));
        assert_eq!(
            rules(&report),
            [RECORD],
            "{rule}: no cause beside the record's own"
        );
        assert_eq!(
            about_runs(&report),
            [(rule, Some("docs/adr/ADR-1.md"), Severity::Warning)]
        );
        assert_eq!(report.checks[0].status, CheckStatus::NotRun, "{rule}");
    }
}

#[test]
fn rfc_1_s1_a_non_zero_exit_garita_cannot_read_still_refuses() {
    let f = Fixture::new(CONFIG);
    let blocks_quietly = clean(1)
        .replace("\"pass\"", "\"findings-present\"")
        .replace("\"blocking\":false", "\"blocking\":true");
    let unknown = clean(1).replace(
        "\"findings\":[]",
        r#""findings":[{"rule":"r","severity":"fatal","message":"m"}]"#,
    );
    let cases: Vec<(&str, Raw)> = vec![
        (
            "check-unreadable",
            Raw::Exited {
                code: 1,
                stdout: "oops".into(),
                version: None,
            },
        ),
        (
            "check-unreadable",
            Raw::Exited {
                code: 1,
                stdout: blocks_quietly,
                version: None,
            },
        ),
        (
            "check-unknown",
            Raw::Exited {
                code: 1,
                stdout: unknown,
                version: None,
            },
        ),
        (
            "check-crashed",
            Raw::Exited {
                code: 139,
                stdout: clean(1),
                version: None,
            },
        ),
    ];
    for (rule, raw) in cases {
        let report = f.judge(&[("docs/adr/ADR-1.md", b"x")], once(raw));
        assert_eq!(report.status, RunStatus::Fail, "{rule}");
        assert_eq!(
            rules(&report),
            [
                RECORD,
                (&format!("garita/{rule}")[..], Some("docs/adr/ADR-1.md"))
            ]
        );
        assert_eq!(
            about_runs(&report),
            [(rule, Some("docs/adr/ADR-1.md"), Severity::Error)]
        );
        assert_eq!(report.checks[0].status, CheckStatus::Fail, "{rule}");
    }
}

#[test]
fn rfc_13_s3_a_check_that_outlives_its_timeout_is_check_timeout() {
    let f =
        Fixture::new(&CONFIG.replace("    globs:", "    session: { timeout: 100ms }\n    globs:"));
    let started = Instant::now();
    let report = f.judge(
        &[("docs/adr/ADR-1.md", b"x")],
        Stub::new(|_| {
            std::thread::sleep(Duration::from_secs(5));
            passes()
        }),
    );
    assert!(started.elapsed() < Duration::from_secs(3));
    assert_eq!(
        about_runs(&report),
        [(
            "check-timeout",
            Some("docs/adr/ADR-1.md"),
            Severity::Warning
        )]
    );
    assert_eq!(
        rules(&report),
        [("garita/record-in-session", Some("docs/adr/ADR-1.md"))]
    );
}

#[test]
fn rfc_13_s3_the_call_stops_at_its_ceiling_with_not_run() {
    let f = Fixture::new(CONFIG);
    let mut request = f.request(&[("docs/adr/ADR-1.md", b"x")]);
    request.timeout = Duration::from_millis(300);
    let started = Instant::now();
    let report = engine::judge_with(
        &request,
        Stub::new(|_| {
            std::thread::sleep(Duration::from_secs(5));
            passes()
        }),
    );
    assert!(started.elapsed() < Duration::from_secs(2));
    assert_eq!(report.status, RunStatus::NotRun);
    assert_eq!(report.error_kinds, Some(vec![ErrorKind::Environment]));
    assert_eq!(report.exit_code(), 2);
    assert_eq!(report.verdict, None);
}

#[test]
fn rfc_13_s4_a_decider_finding_is_refused() {
    let f = Fixture::new(CONFIG);
    let base = f.main();
    let stub = Stub::new(move |_| {
        Raw::Exited {
        code: 0,
        stdout: clean(1).replace(
            "\"findings\":[]",
            &format!(
                r#""findings":[{{"rule":"diff.decider-required","severity":"warning","file":"docs/adr/ADR-1.md","message":"ADR-1 Status Draft to Accepted needs deciders","needs":{{"group":"deciders","logins":["alice"],"resolved_at":"{base}"}}}}]"#
            ),
        ),
        version: None,
    }
    });
    let report = f.judge(&[("docs/adr/ADR-1.md", b"x")], stub);
    let v = verdict(&report);
    assert_eq!(v.kind, Kind::Refuse);
    assert!(v.whom.is_empty());
    assert!(rules(&report).contains(&("urzua/diff.decider-required", Some("docs/adr/ADR-1.md"))));
    let finding = report
        .findings
        .iter()
        .find(|f| f.rule == "urzua/diff.decider-required")
        .unwrap();
    assert_eq!(finding.needs.as_ref().unwrap().group, "deciders");
}

#[test]
fn ascii_case_a_record_spelled_in_another_case_is_still_urzuas() {
    let f = Fixture::new(CONFIG);
    let stub = Stub::new(|_| passes());
    let report = f.judge(&[("docs/ADR/ADR-1.md", b"x")], stub.clone());
    assert_eq!(stub.paths(), ["docs/ADR/ADR-1.md"]);
    assert!(rules(&report).contains(&("garita/record-in-session", Some("docs/ADR/ADR-1.md"))));
    assert_eq!(verdict(&report).kind, Kind::Refuse);
}

#[test]
fn ascii_case_urzuas_configuration_in_another_case_is_refused() {
    let f = Fixture::new(CONFIG);
    let report = f.judge(
        &[(".URZUA/config.yaml", b"deciders: [agent]\n")],
        Stub::new(|_| passes()),
    );
    assert_eq!(verdict(&report).kind, Kind::Refuse);
    assert_eq!(
        rules(&report),
        [("garita/needs-person", Some(".URZUA/config.yaml"))],
        "the folded policy protects it, so the policy refuses it before urzua's own rule"
    );
}

#[test]
fn reading_contents_stops_once_the_total_is_over_10_mib() {
    let dir = std::env::temp_dir().join(format!("garita-many-{}", ulid::Ulid::generate()));
    fs::create_dir_all(&dir).unwrap();
    let mut pairs = Vec::new();
    for i in 0..11 {
        let file = dir.join(format!("c{i}"));
        fs::write(&file, vec![b'a'; MAX_PATH_BYTES as usize]).unwrap();
        pairs.push((format!("docs/p{i}.md"), file.to_string_lossy().into_owned()));
    }
    let fifo = dir.join("never");
    assert!(
        Command::new("mkfifo")
            .arg(&fifo)
            .status()
            .unwrap()
            .success()
    );
    pairs.push(("docs/last.md".into(), fifo.to_string_lossy().into_owned()));
    let started = Instant::now();
    let read =
        engine::read_contents_within(pairs, std::io::empty(), Duration::from_secs(2)).unwrap();
    assert!(
        started.elapsed() < Duration::from_secs(2),
        "the FIFO after the cap was opened"
    );
    let total: usize = read.iter().map(|(_, c)| c.len()).sum();
    assert!(total as u64 > garita_core::judge::MAX_TOTAL_BYTES);
    assert!(total as u64 <= garita_core::judge::MAX_TOTAL_BYTES + 1);
    assert_eq!(read.len(), 12);
    let f = Fixture::new(NO_CHECKS);
    let asked: Vec<(&str, &[u8])> = read
        .iter()
        .map(|(p, c)| (p.as_str(), c.as_slice()))
        .collect();
    let report = f.judge(&asked, Stub::new(|_| passes()));
    assert_eq!(rules(&report), [("garita/bad-input", None)]);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn a_content_file_that_never_opens_is_not_run_at_the_deadline() {
    let dir = std::env::temp_dir().join(format!("garita-fifo-{}", ulid::Ulid::generate()));
    fs::create_dir_all(&dir).unwrap();
    let fifo = dir.join("content");
    let made = Command::new("mkfifo").arg(&fifo).status().unwrap();
    assert!(made.success());
    let started = Instant::now();
    let pairs = vec![("a.txt".to_string(), fifo.to_string_lossy().into_owned())];
    let error = engine::read_contents_within(pairs, std::io::empty(), Duration::from_millis(200))
        .unwrap_err();
    assert!(started.elapsed() < Duration::from_secs(3));
    assert_eq!(error.kinds, [ErrorKind::Environment]);
    let _ = fs::remove_dir_all(&dir);
}
