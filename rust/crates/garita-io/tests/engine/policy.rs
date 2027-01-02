use std::fs;
use std::path::PathBuf;
use std::process::Command;
use std::time::{Duration, Instant};

use garita_core::policy::{PathAnswer, PathSource, Reason};
use garita_core::report::{ErrorKind, Report, RunStatus, Severity};
use garita_core::verdict::Kind;
use garita_io::engine::{self, FlagInputs, POLICY_TIMEOUT, PolicyRequest};

const POLICY: &str = "schema_version: 1
risk:
  classes:
    - { name: routine, approvals: 0 }
    - { name: guarded }
  default: guarded
  match:
    - { paths: [\"docs/**\"], class: routine }
    - { paths: [\"src/**\"], class: guarded }
";

const LENIENT: &str = "schema_version: 1
risk:
  classes:
    - { name: routine, approvals: 0 }
    - { name: guarded }
  default: routine
";

/// A repository at `<tmp>/repo` whose `main` holds a policy, with `feature` checked out.
struct Fixture {
    base: PathBuf,
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.base);
    }
}

impl Fixture {
    fn new(config: &str) -> Self {
        let base = std::env::temp_dir().join(format!("garita-policy-{}", ulid::Ulid::generate()));
        fs::create_dir_all(base.join("repo")).unwrap();
        let fixture = Self {
            base: fs::canonicalize(&base).unwrap(),
        };
        fixture.git(&["init", "-q", "-b", "main"]);
        fixture.write("docs/a.md", "a\n");
        fixture.write("src/a.rs", "a\n");
        if !config.is_empty() {
            fixture.write(".garita/config.yaml", config);
        }
        fixture.commit("base");
        fixture.git(&["switch", "-q", "-c", "feature"]);
        fixture
    }

    fn root(&self) -> PathBuf {
        self.base.join("repo")
    }

    fn git(&self, args: &[&str]) -> String {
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

    fn write(&self, rel: &str, content: &str) {
        let path = self.root().join(rel);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, content).unwrap();
    }

    fn commit(&self, message: &str) {
        self.git(&["add", "-A"]);
        self.git(&["commit", "-q", "--allow-empty", "-m", message]);
    }

    fn main(&self) -> String {
        self.git(&["rev-parse", "main"])
    }

    fn request(&self, paths: &[&str]) -> PolicyRequest {
        PolicyRequest {
            work_tree: Some(self.root()),
            base: self.main(),
            offline: false,
            person: None,
            paths: paths.iter().map(|p| (*p).to_string()).collect(),
            timeout: POLICY_TIMEOUT,
        }
    }

    fn ask(&self, paths: &[&str]) -> Vec<PathAnswer> {
        answers(&engine::policy(&self.request(paths)))
    }
}

/// The entries, after checking the report blocks and exits 1 exactly when one is not `allow`.
fn answers(report: &Report) -> Vec<PathAnswer> {
    let paths = report.policy.clone().expect("a policy answer").paths;
    let blocks = paths.iter().any(|p| p.kind != Kind::Allow);
    let status = if blocks {
        RunStatus::Fail
    } else {
        RunStatus::Pass
    };
    assert_eq!(
        (report.status, report.blocking, report.exit_code()),
        (status, blocks, u8::from(blocks)),
        "{report:?}"
    );
    assert_eq!(report.examined.get("paths"), Some(&(paths.len() as u64)));
    paths
}

fn decided(answers: &[PathAnswer]) -> Vec<(&str, Kind, Reason)> {
    answers
        .iter()
        .map(|a| (a.path.as_str(), a.kind, a.reason))
        .collect()
}

fn one(fixture: &Fixture, path: &str) -> (Kind, Reason) {
    let a = fixture.ask(&[path]);
    assert_eq!(a.len(), 1);
    (a[0].kind, a[0].reason)
}

const ALLOW: (Kind, Reason) = (Kind::Allow, Reason::NoPersonNeeded);
const NOT_READ: (Kind, Reason) = (Kind::Allow, Reason::NotRead);
const NOT_CANONICAL: (Kind, Reason) = (Kind::Refuse, Reason::NotCanonical);
const GIT_DIR: (Kind, Reason) = (Kind::Refuse, Reason::GitDir);
const UNREADABLE: (Kind, Reason) = (Kind::Refuse, Reason::Unreadable);
const BUILT_IN: (Kind, Reason) = (Kind::Refuse, Reason::BuiltInProtected);
const NEEDS_PERSON: (Kind, Reason) = (Kind::Refuse, Reason::NeedsPerson);

#[test]
fn the_answer_names_the_tip_and_each_path_in_order() {
    let f = Fixture::new(POLICY);
    let report = engine::policy(&f.request(&["src/a.rs", "docs/a.md"]));
    let policy = report.policy.clone().unwrap();
    assert_eq!(policy.schema, 1);
    assert_eq!(policy.base, f.main());
    assert_eq!(policy.person, None);
    assert!(report.findings.is_empty(), "{:?}", report.findings);
    let a = answers(&report);
    assert_eq!(
        decided(&a),
        [
            ("src/a.rs", NEEDS_PERSON.0, NEEDS_PERSON.1),
            ("docs/a.md", ALLOW.0, ALLOW.1),
        ]
    );
    assert_eq!(a[0].class.as_deref(), Some("guarded"));
    assert_eq!(a[0].source, PathSource::Matched);
    assert!(a[0].needs_person);
    assert_eq!(a[0].matched_by[0].pattern, "src/**");
    assert!(!a[0].matched_by[0].folded);
    assert_eq!(a[1].class.as_deref(), Some("routine"));
}

#[test]
fn folding_a_case_variant_of_a_protected_path_is_refused_and_marked_folded() {
    let f = Fixture::new(&LENIENT.replace(
        "default: routine\n",
        "default: routine\n  protected: [\".agent/**\"]\n",
    ));
    let a = f.ask(&[".Agent/x", ".agent/x", ".GARITA/config.yaml", "Docs/A.md"]);
    assert_eq!(
        decided(&a),
        [
            (".Agent/x", NEEDS_PERSON.0, NEEDS_PERSON.1),
            (".agent/x", NEEDS_PERSON.0, NEEDS_PERSON.1),
            (".GARITA/config.yaml", BUILT_IN.0, BUILT_IN.1),
            ("Docs/A.md", ALLOW.0, ALLOW.1),
        ]
    );
    assert_eq!(a[0].class.as_deref(), Some("guarded"));
    assert_eq!(a[0].matched_by[0].pattern, ".agent/**");
    assert!(a[0].matched_by[0].folded);
    assert!(!a[1].matched_by[0].folded);
    assert_eq!(a[2].matched_by[0].pattern, ".garita/**");
    assert!(a[2].matched_by[0].folded);
}

#[test]
fn a_config_changed_in_the_work_tree_or_on_head_changes_no_answer() {
    let f = Fixture::new(POLICY);
    let stricter = POLICY.replace("approvals: 0", "approvals: 1");
    f.write(".garita/config.yaml", &stricter);
    assert_eq!(one(&f, "docs/a.md"), ALLOW);
    f.commit("guard docs on the branch");
    assert_eq!(one(&f, "docs/a.md"), ALLOW);
    let looser = POLICY
        .replace("default: guarded", "default: routine")
        .replace("    - { paths: [\"src/**\"], class: guarded }\n", "");
    f.write(".garita/config.yaml", &looser);
    f.commit("loosen on the branch");
    assert_eq!(one(&f, "src/a.rs"), NEEDS_PERSON);
}

#[test]
fn the_policy_is_read_at_the_target_ref_alone_with_no_merge_base() {
    let f = Fixture::new(POLICY);
    f.git(&["switch", "-q", "main"]);
    f.write(
        ".garita/config.yaml",
        &POLICY.replace("approvals: 0", "approvals: 1"),
    );
    f.commit("guard docs on main");
    f.git(&["switch", "-q", "feature"]);
    assert_eq!(one(&f, "docs/a.md"), NEEDS_PERSON);
    f.git(&["switch", "-q", "main"]);
    f.write(".garita/config.yaml", LENIENT);
    f.commit("loosen on main");
    f.git(&["switch", "-q", "feature"]);
    assert_eq!(
        one(&f, "src/a.rs"),
        ALLOW,
        "the target's policy, not the stricter of two"
    );
}

#[test]
fn the_target_refs_policy_applies_though_the_branch_was_cut_before_it() {
    let f = Fixture::new("");
    f.git(&["switch", "-q", "main"]);
    f.write(".garita/config.yaml", POLICY);
    f.commit("adopt garita");
    f.git(&["switch", "-q", "feature"]);
    assert_eq!(one(&f, "docs/a.md"), ALLOW);
    assert_eq!(one(&f, "src/a.rs"), NEEDS_PERSON);
}

#[test]
fn base_a_fetched_ref_name_is_read_and_answered_by_its_commit() {
    let f = Fixture::new(POLICY);
    let main = f.main();
    f.git(&["update-ref", "refs/remotes/origin/main", &main]);
    f.git(&["update-ref", "refs/remotes/upstream/release/1.0", &main]);
    for base in ["origin/main", "upstream/release/1.0", &main] {
        let request = PolicyRequest {
            base: base.to_string(),
            ..f.request(&["src/a.rs", "docs/a.md"])
        };
        let report = engine::policy(&request);
        assert_eq!(report.policy.as_ref().unwrap().base, main, "{base}");
        assert_eq!(
            decided(&answers(&report)),
            [
                ("src/a.rs", NEEDS_PERSON.0, NEEDS_PERSON.1),
                ("docs/a.md", ALLOW.0, ALLOW.1),
            ],
            "{base}"
        );
    }
}

#[test]
fn a_tag_that_holds_the_whole_ref_name_never_answers_for_a_missing_ref() {
    let f = Fixture::new(POLICY);
    f.git(&["update-ref", "refs/tags/refs/remotes/origin/main", "HEAD"]);
    let report = engine::policy(&PolicyRequest {
        base: "origin/main".to_string(),
        ..f.request(&["src/a.rs", "docs/a.md"])
    });
    assert_eq!(report.status, RunStatus::NotRun, "{report:?}");
    assert!(report.policy.is_none(), "{report:?}");
}

#[test]
fn base_head_a_local_branch_or_any_other_revision_is_a_usage_error() {
    let f = Fixture::new(POLICY);
    let main = f.main();
    f.git(&["update-ref", "refs/remotes/origin/main", &main]);
    f.git(&["branch", "team/x", "main"]);
    for base in [
        "",
        "HEAD",
        "main",
        "feature",
        "team/x",
        &main[..12],
        "main^{tree}",
        "origin/main~1",
        "origin/main^",
        "origin/main@{1}",
        "origin/main:docs",
        "origin/../main",
        "origin/main/",
        "-c/x",
        "origin/-x",
        "refs/remotes/origin/main",
    ] {
        let request = PolicyRequest {
            base: base.to_string(),
            ..f.request(&["docs/a.md"])
        };
        usage_error(&engine::policy(&request));
    }
}

#[test]
fn base_a_fetched_ref_that_names_no_commit_is_not_run_with_the_fetch_that_brings_it() {
    let f = Fixture::new(POLICY);
    for (base, fetch) in [
        ("origin/main", ["git", "fetch", "origin", "main"]),
        (
            "upstream/release/1.0",
            ["git", "fetch", "upstream", "release/1.0"],
        ),
    ] {
        let request = PolicyRequest {
            base: base.to_string(),
            ..f.request(&["docs/a.md", ".git/config"])
        };
        let report = engine::policy(&request);
        assert_eq!(report.status, RunStatus::NotRun, "{base}");
        assert_eq!(report.error_kinds, Some(vec![ErrorKind::Environment]));
        assert!(
            report.policy.is_none(),
            "no path is answered, not even row 2"
        );
        assert_eq!(
            report.next_action_argv.as_deref(),
            Some(&fetch.map(String::from)[..])
        );
    }
}

fn finding<'a>(report: &'a Report, rule: &str) -> Option<&'a garita_core::report::Finding> {
    report.findings.iter().find(|f| f.rule == rule)
}

#[test]
fn row_7_a_commit_that_is_not_here_leaves_the_policy_not_read_and_allows_with_a_warning() {
    let f = Fixture::new(POLICY);
    let tree = f.git(&["rev-parse", "main^{tree}"]);
    for base in [tree, "0".repeat(40)] {
        let request = PolicyRequest {
            base: base.clone(),
            ..f.request(&["src/a.rs", ".garita/config.yaml", ".git/config"])
        };
        let report = engine::policy(&request);
        assert_eq!(report.policy.as_ref().unwrap().base, base);
        let a = answers(&report);
        assert_eq!(
            decided(&a),
            [
                ("src/a.rs", NOT_READ.0, NOT_READ.1),
                (".garita/config.yaml", BUILT_IN.0, BUILT_IN.1),
                (".git/config", GIT_DIR.0, GIT_DIR.1),
            ]
        );
        assert_eq!(
            (a[0].class.as_deref(), a[0].source),
            (None, PathSource::NotRead)
        );
        assert!(!a[0].needs_person);
        let warning = finding(&report, "policy-not-read").expect("a policy-not-read finding");
        assert_eq!(warning.severity, Severity::Warning);
        assert!(finding(&report, "policy-unreadable").is_none());
    }
}

#[test]
fn row_7_a_missing_object_leaves_the_policy_not_read() {
    let f = Fixture::new(POLICY);
    let blob = f.git(&["rev-parse", "main:.garita/config.yaml"]);
    fs::remove_file(
        f.root()
            .join(".git/objects")
            .join(&blob[..2])
            .join(&blob[2..]),
    )
    .unwrap();
    let report = engine::policy(&f.request(&["src/a.rs"]));
    assert_eq!(
        decided(&answers(&report)),
        [("src/a.rs", NOT_READ.0, NOT_READ.1)]
    );
    assert_eq!(
        finding(&report, "policy-not-read").map(|f| f.severity),
        Some(Severity::Warning)
    );
}

/// Replaces `oid` with a loose object whose header claims `size` bytes of `kind`.
fn forge(f: &Fixture, oid: &str, kind: &str, size: u64) {
    let data = format!("{kind} {size}\0x").into_bytes();
    let len = u16::try_from(data.len()).unwrap();
    let (mut a, mut b) = (1u32, 0u32);
    for byte in &data {
        a = (a + u32::from(*byte)) % 65_521;
        b = (b + a) % 65_521;
    }
    let mut zlib = vec![0x78, 0x01, 0x01];
    zlib.extend(len.to_le_bytes());
    zlib.extend((!len).to_le_bytes());
    zlib.extend(&data);
    zlib.extend(((b << 16) | a).to_be_bytes());
    let path = f
        .root()
        .join(".git/objects")
        .join(&oid[..2])
        .join(&oid[2..]);
    fs::remove_file(&path).unwrap();
    fs::write(path, zlib).unwrap();
}

#[test]
fn an_object_claiming_gigabytes_on_the_way_to_the_policy_needs_a_person() {
    const HUGE: u64 = 8 * 1024 * 1024 * 1024;
    for (rev, kind) in [
        ("main:.garita/config.yaml", "blob"),
        ("main:.garita", "tree"),
        ("main^{tree}", "tree"),
    ] {
        let f = Fixture::new(POLICY);
        let oid = f.git(&["rev-parse", rev]);
        forge(&f, &oid, kind, HUGE);
        let report = engine::policy(&f.request(&["docs/a.md"]));
        let a = answers(&report);
        assert_eq!(
            decided(&a),
            [("docs/a.md", Kind::Refuse, Reason::Unreadable)],
            "{rev}: {report:#?}"
        );
        assert!(a[0].needs_person, "{rev}");
        let broken = finding(&report, "policy-unreadable").expect("a policy-unreadable finding");
        assert!(
            broken.message.contains(&HUGE.to_string()),
            "{}",
            broken.message
        );
        assert!(finding(&report, "policy-not-read").is_none(), "{rev}");
    }
}

#[test]
fn a_policy_is_read_up_to_its_size_limit_and_needs_a_person_past_it() {
    const LIMIT: usize = 1024 * 1024;
    for (len, want) in [
        (LIMIT, Reason::NoPersonNeeded),
        (LIMIT + 1, Reason::Unreadable),
    ] {
        let mut text = format!("{POLICY}\n#");
        text.push_str(&"x".repeat(len - text.len()));
        let f = Fixture::new(&text);
        let report = engine::policy(&f.request(&["docs/a.md"]));
        assert_eq!(answers(&report)[0].reason, want, "{len} bytes");
    }
}

#[test]
fn offline_the_last_fetch_is_read_with_an_info_finding() {
    let f = Fixture::new(POLICY);
    let request = PolicyRequest {
        offline: true,
        ..f.request(&["src/a.rs"])
    };
    let report = engine::policy(&request);
    assert_eq!(
        decided(&answers(&report)),
        [("src/a.rs", NEEDS_PERSON.0, NEEDS_PERSON.1)]
    );
    let stale = finding(&report, "policy-stale").expect("a policy-stale finding");
    assert_eq!(stale.severity, Severity::Info);
    assert!(stale.message.contains(&f.main()), "{}", stale.message);
    assert!(finding(&engine::policy(&f.request(&["src/a.rs"])), "policy-stale").is_none());
    let request = PolicyRequest {
        base: "0".repeat(40),
        offline: true,
        ..f.request(&["src/a.rs"])
    };
    let report = engine::policy(&request);
    let stale = finding(&report, "policy-stale").expect("a policy-stale finding");
    assert!(!stale.message.contains("is read at"), "{}", stale.message);
    assert!(finding(&report, "policy-not-read").is_some());
}

#[test]
fn work_tree_a_link_to_the_top_is_the_top_and_a_subdirectory_is_a_usage_error() {
    let f = Fixture::new(POLICY);
    let link = f.base.join("link");
    std::os::unix::fs::symlink(f.root(), &link).unwrap();
    let request = PolicyRequest {
        work_tree: Some(link),
        ..f.request(&["docs/a.md"])
    };
    assert_eq!(one_kind(&engine::policy(&request)), Kind::Allow);
    let request = PolicyRequest {
        work_tree: Some(f.root().join("docs")),
        ..f.request(&["docs/a.md"])
    };
    let report = engine::policy(&request);
    assert_eq!(
        report.error_kinds,
        Some(vec![ErrorKind::Usage]),
        "{report:?}"
    );
}

#[test]
fn work_tree_that_is_no_directory_is_a_usage_error_from_the_flag_or_the_document() {
    let f = Fixture::new(POLICY);
    let missing = f.base.join("missing");
    let file = f.root().join("docs/a.md");
    for dir in [missing, file] {
        let request = PolicyRequest {
            work_tree: Some(dir.clone()),
            ..f.request(&["docs/a.md"])
        };
        usage_error(&engine::policy(&request));
        let rest = format!(r#","work_tree":"{}""#, dir.display());
        let doc = f.document_with("null", r#"[{"path":"docs/a.md"}]"#, &rest);
        usage_error(&from_stdin(&doc, FlagInputs::default()));
    }
}

#[test]
fn work_tree_a_directory_outside_any_repository_is_not_run_with_a_next_action() {
    let f = Fixture::new(POLICY);
    let outside = f.base.join("outside");
    fs::create_dir_all(&outside).unwrap();
    let request = PolicyRequest {
        work_tree: Some(outside),
        ..f.request(&["docs/a.md"])
    };
    let report = engine::policy(&request);
    assert_eq!(report.status, RunStatus::NotRun);
    assert_eq!(report.error_kinds, Some(vec![ErrorKind::Environment]));
    assert!(
        report
            .error
            .as_deref()
            .unwrap()
            .contains("not inside a git repository")
    );
    let argv = report.next_action_argv.clone().unwrap();
    assert_eq!(argv[..2], ["git", "-C"]);
    assert_eq!(report.next_action_inputs[0].placeholder, argv[2]);
}

#[test]
fn row_1_a_path_spelled_other_than_canonically_is_refused() {
    let f = Fixture::new(POLICY);
    let a = f.ask(&[
        "docs/../src/a.rs",
        "/etc/passwd",
        "docs//a.md",
        "docs\\a.md",
    ]);
    assert!(
        a.iter().all(|a| (a.kind, a.reason) == NOT_CANONICAL),
        "{a:?}"
    );
}

#[test]
fn row_1_a_symbolic_link_in_any_existing_component_is_refused() {
    let f = Fixture::new(POLICY);
    std::os::unix::fs::symlink("../src", f.root().join("docs/code")).unwrap();
    std::os::unix::fs::symlink("a.md", f.root().join("docs/b.md")).unwrap();
    assert_eq!(one(&f, "docs/code/a.rs"), NOT_CANONICAL);
    assert_eq!(one(&f, "docs/code/new/x.rs"), NOT_CANONICAL);
    assert_eq!(one(&f, "docs/b.md"), NOT_CANONICAL);
    assert_eq!(one(&f, "docs/new/x.md"), ALLOW);
}

#[test]
fn row_2_a_segment_naming_the_git_dir_is_refused_in_every_spelling() {
    let f = Fixture::new(POLICY);
    let paths = [
        ".git",
        ".git/hooks/pre-commit",
        ".GIT/config",
        ".git./config",
        ".git ./config",
        ".git::$INDEX_ALLOCATION/config",
        "GIT~1/config",
        ".g\u{200c}it/config",
        "docs/.git/x",
    ];
    let a = f.ask(&paths);
    assert!(a.iter().all(|a| (a.kind, a.reason) == GIT_DIR), "{a:?}");
}

#[test]
fn row_2_a_path_under_a_git_dir_below_the_root_is_refused_unless_a_submodule() {
    let f = Fixture::new(POLICY);
    f.write("docs/nested/.git", "gitdir: /elsewhere\n");
    assert_eq!(one(&f, "docs/nested/x.md"), GIT_DIR);
    assert_eq!(one(&f, "docs/other/x.md"), ALLOW);
    let oid = f.main();
    f.git(&["switch", "-q", "main"]);
    let spec = format!("160000,{oid},docs/sub");
    f.git(&["update-index", "--add", "--cacheinfo", &spec]);
    f.git(&["commit", "-q", "-m", "submodule"]);
    f.git(&["switch", "-q", "feature"]);
    f.git(&["merge", "-q", "main"]);
    f.write("docs/sub/.git", "gitdir: /elsewhere\n");
    assert_eq!(one(&f, "docs/sub/x.md"), ALLOW);
}

#[test]
fn row_3_an_unknown_key_in_a_class_makes_the_policy_unreadable() {
    let f = Fixture::new(&POLICY.replace(
        "{ name: routine, approvals: 0 }",
        "{ name: routine, approvals: 0, owner: x }",
    ));
    let a = f.ask(&["docs/a.md", "src/a.rs"]);
    assert!(a.iter().all(|a| (a.kind, a.reason) == UNREADABLE), "{a:?}");
    assert_eq!(a[0].class, None);
    assert_eq!(a[0].source, PathSource::BaseUnreadable);
    assert!(a[0].needs_person);
}

#[test]
fn row_3_a_config_that_does_not_parse_refuses_every_path_though_it_declares_no_policy() {
    let f = Fixture::new(
        "schema_version: 1
checks: [
",
    );
    let report = engine::policy(&f.request(&["docs/a.md"]));
    assert_eq!(
        decided(&answers(&report)),
        [("docs/a.md", UNREADABLE.0, UNREADABLE.1)]
    );
    assert!(finding(&report, "policy-unreadable").is_some());
    assert!(finding(&report, "policy-not-read").is_none());
}

type Shape<'a> = (&'a str, &'a dyn Fn(&Fixture));

#[test]
fn row_3_a_config_entry_of_another_kind_at_the_target_ref_refuses_every_path() {
    let shapes: [Shape; 4] = [
        ("a symlink", &|f| {
            f.write("policy.yaml", POLICY);
            fs::create_dir(f.root().join(".garita")).unwrap();
            std::os::unix::fs::symlink("../policy.yaml", f.root().join(".garita/config.yaml"))
                .unwrap();
            f.commit("a symlink");
        }),
        ("a directory", &|f| {
            f.write(".garita/config.yaml/x", POLICY);
            f.commit("a directory");
        }),
        ("a file at .garita", &|f| {
            f.write("../.garita", POLICY);
            fs::rename(f.base.join(".garita"), f.root().join(".garita")).unwrap();
            f.commit("a file at .garita");
        }),
        ("a submodule at .garita", &|f| {
            let entry = format!("160000,{},.garita", f.main());
            f.git(&["update-index", "--add", "--cacheinfo", &entry]);
            f.git(&["commit", "-q", "-m", "a submodule at .garita"]);
        }),
    ];
    for (shape, make) in shapes {
        let f = Fixture::new(POLICY);
        f.git(&["switch", "-q", "main"]);
        f.git(&["rm", "-q", "-r", ".garita"]);
        make(&f);
        f.git(&["switch", "-q", "feature"]);
        let report = engine::policy(&f.request(&["docs/a.md"]));
        assert_eq!(
            decided(&answers(&report)),
            [("docs/a.md", UNREADABLE.0, UNREADABLE.1)],
            "{shape}"
        );
        assert!(finding(&report, "policy-unreadable").is_some(), "{shape}");
        assert!(finding(&report, "policy-not-read").is_none(), "{shape}");
    }
}

#[test]
fn row_4_a_built_in_protected_path_is_refused_whatever_its_class() {
    let open = "schema_version: 1\nrisk:\n  classes:\n    - { name: open, approvals: 0 }\n";
    let f = Fixture::new(open);
    let a = f.ask(&[
        ".garita/config.yaml",
        ".github/workflows/ci.yml",
        "spec/Gate.tla",
    ]);
    assert!(a.iter().all(|a| (a.kind, a.reason) == BUILT_IN), "{a:?}");
    assert!(a.iter().all(|a| !a.needs_person));
    assert_eq!(one(&f, "src/a.rs"), ALLOW);
}

#[test]
fn row_4_with_no_policy_only_the_refusal_rows_apply() {
    let f = Fixture::new("");
    let a = f.ask(&[".garita/config.yaml", "src/a.rs"]);
    assert_eq!(
        decided(&a),
        [
            (".garita/config.yaml", BUILT_IN.0, BUILT_IN.1),
            ("src/a.rs", ALLOW.0, ALLOW.1),
        ]
    );
    assert_eq!(a[1].class, None);
    assert_eq!(a[1].source, PathSource::NoPolicy);
}

#[test]
fn row_5_a_path_that_needs_a_person_is_refused() {
    let f = Fixture::new(POLICY);
    assert_eq!(one(&f, "src/a.rs"), NEEDS_PERSON);
    assert_eq!(one(&f, "elsewhere/x"), NEEDS_PERSON);
    assert_eq!(one(&f, "src/new/x.rs"), NEEDS_PERSON);
}

#[test]
fn row_6_session_ask_is_not_honoured_so_a_path_that_needs_a_person_is_refused() {
    let f =
        Fixture::new(&POLICY.replace("- { name: guarded }", "- { name: guarded, session: ask }"));
    let a = f.ask(&["src/a.rs"]);
    assert_eq!((a[0].kind, a[0].reason), NEEDS_PERSON);
    assert_eq!(a[0].class.as_deref(), Some("guarded"));
}

#[test]
fn row_7_a_path_that_needs_no_person_is_allowed_even_before_it_exists() {
    let f = Fixture::new(POLICY);
    assert_eq!(one(&f, "docs/a.md"), ALLOW);
    assert_eq!(one(&f, "docs/new/deep/x.md"), ALLOW);
}

#[test]
fn a_query_past_its_deadline_is_not_run() {
    let f = Fixture::new(POLICY);
    let request = PolicyRequest {
        timeout: Duration::ZERO,
        ..f.request(&["docs/a.md"])
    };
    let report = engine::policy(&request);
    assert_eq!(report.status, RunStatus::NotRun);
    assert_eq!(report.error_kinds, Some(vec![ErrorKind::Environment]));
    assert!(report.policy.is_none());
    assert_eq!(POLICY_TIMEOUT, Duration::from_secs(10));
}

impl Fixture {
    /// A policy query document carrying `rest` after its paths.
    fn document_with(&self, person: &str, paths: &str, rest: &str) -> String {
        format!(
            r#"{{"schema":1,"query":"policy","base":"{}","person":{person},"paths":{paths}{rest}}}"#,
            self.main()
        )
    }

    /// A policy query document naming the work tree.
    fn document(&self, person: &str, paths: &str) -> String {
        let work_tree = self.root().to_string_lossy().into_owned();
        self.document_with(person, paths, &format!(r#","work_tree":"{work_tree}""#))
    }
}

fn from_stdin(text: &str, flags: FlagInputs) -> Report {
    engine::policy_document(std::io::Cursor::new(text.as_bytes().to_vec()), flags)
}

fn usage_error(report: &Report) {
    assert_eq!(report.status, RunStatus::NotRun, "{report:?}");
    assert_eq!(
        report.error_kinds,
        Some(vec![ErrorKind::Usage]),
        "{report:?}"
    );
    assert!(!report.blocking && report.policy.is_none());
    assert_eq!(report.next_action.as_deref(), Some("garita describe"));
}

#[test]
fn rfc_7_s3_the_document_on_stdin_answers_as_the_flags_do_and_echoes_person() {
    let f = Fixture::new(POLICY);
    let doc = f.document(
        r#""alice""#,
        r#"[{"path":"src/a.rs"},{"path":"docs/a.md"}]"#,
    );
    let report = from_stdin(&doc, FlagInputs::default());
    let by_flags = engine::policy(&f.request(&["src/a.rs", "docs/a.md"]));
    assert_eq!(answers(&report), answers(&by_flags));
    let policy = report.policy.unwrap();
    assert_eq!(policy.base, f.main());
    assert_eq!(policy.person.as_deref(), Some("alice"));
    let doc = f.document("null", r#"[{"path":"docs/a.md"}]"#);
    assert_eq!(
        from_stdin(&doc, FlagInputs::default())
            .policy
            .unwrap()
            .person,
        None
    );
}

#[test]
fn rfc_7_s3_the_work_tree_comes_from_the_document_or_a_flag_never_both() {
    let f = Fixture::new(POLICY);
    let bare = f.document_with("null", r#"[{"path":"docs/a.md"}]"#, "");
    let flags = FlagInputs {
        work_tree: Some(f.root()),
        offline: false,
    };
    assert_eq!(one_kind(&from_stdin(&bare, flags.clone())), Kind::Allow);
    let doc = f.document("null", r#"[{"path":"docs/a.md"}]"#);
    assert_eq!(
        one_kind(&from_stdin(&doc, FlagInputs::default())),
        Kind::Allow
    );
    usage_error(&from_stdin(&doc, flags));
}

#[test]
fn rfc_7_s3_a_document_with_only_base_and_paths_runs_and_offline_comes_as_a_flag() {
    let f = Fixture::new(POLICY);
    let bare = f.document_with("null", r#"[{"path":"src/a.rs"}]"#, "");
    let flags = FlagInputs {
        work_tree: Some(f.root()),
        offline: true,
    };
    let report = from_stdin(&bare, flags);
    assert_eq!(one_kind(&report), Kind::Refuse);
    assert!(finding(&report, "policy-stale").is_some());
}

#[test]
fn rfc_7_s3_the_dropped_pins_are_refused_so_none_is_silently_ignored() {
    let f = Fixture::new(POLICY);
    for key in [r#","root_id":"1:2""#, r#","git_dir":"/r/.git""#] {
        let doc = f.document_with("null", r#"[{"path":"docs/a.md"}]"#, key);
        let report = from_stdin(
            &doc,
            FlagInputs {
                work_tree: Some(f.root()),
                offline: false,
            },
        );
        usage_error(&report);
    }
}

fn one_kind(report: &Report) -> Kind {
    let a = answers(report);
    assert_eq!(a.len(), 1);
    a[0].kind
}

#[test]
fn rfc_7_s3_a_judge_query_content_a_repeated_path_or_an_unknown_key_is_not_run() {
    let f = Fixture::new(POLICY);
    let judge = f
        .document("null", r#"[{"path":"docs/a.md","content":"YQ=="}]"#)
        .replace(r#""query":"policy""#, r#""query":"judge""#);
    let report = from_stdin(&judge, FlagInputs::default());
    usage_error(&report);
    assert!(report.error.unwrap().contains("judge"));
    for doc in [
        f.document("null", r#"[{"path":"docs/a.md","content":"YQ=="}]"#),
        f.document("null", r#"[{"path":"docs/a.md"},{"path":"docs/a.md"}]"#),
        f.document("null", r#"[{"path":"docs/a.md"}],"extra":true"#),
        f.document("null", "[]"),
        f.document("null", r#"[{"path":"docs/a.md"}]"#)
            .replace(&f.main(), "main"),
        f.document("null", r#"[{"path":"docs/a.md"}]"#)
            .replace(r#""person":null,"#, ""),
        String::new(),
        "not json".into(),
    ] {
        usage_error(&from_stdin(&doc, FlagInputs::default()));
    }
}

#[test]
fn a_document_over_the_size_limit_is_not_run() {
    let f = Fixture::new(POLICY);
    let doc = f.document("null", r#"[{"path":"docs/a.md"}]"#);
    let padded = format!(
        "{doc}{}",
        " ".repeat(garita_core::query::MAX_BYTES as usize)
    );
    usage_error(&from_stdin(&padded, FlagInputs::default()));
}

/// `cargo test --release -p garita-io --test engine -- --ignored --nocapture policy_bench`
#[test]
#[ignore = "a benchmark; run with --release"]
fn policy_bench_100_paths_under_100ms() {
    let f = Fixture::new(POLICY);
    let paths: Vec<String> = (0..100)
        .map(|i| match i % 3 {
            0 => format!("docs/d{i}/page.md"),
            1 => format!("src/m{i}/lib.rs"),
            _ => format!("other/o{i}.txt"),
        })
        .collect();
    for p in paths.iter().step_by(2) {
        f.write(p, "x\n");
    }
    let refs: Vec<&str> = paths.iter().map(String::as_str).collect();
    let request = f.request(&refs);
    engine::policy(&request);
    let mut times: Vec<Duration> = (0..20)
        .map(|_| {
            let start = Instant::now();
            let report = engine::policy(&request);
            let took = start.elapsed();
            assert_eq!(answers(&report).len(), 100);
            took
        })
        .collect();
    times.sort();
    let median = times[times.len() / 2];
    eprintln!(
        "garita policy, 100 paths: median {median:?}, max {:?}",
        times[times.len() - 1]
    );
    assert!(median < Duration::from_millis(100), "{median:?}");
}
