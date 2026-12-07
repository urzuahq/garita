use std::fs;
use std::os::unix::fs::MetadataExt;
use std::path::PathBuf;
use std::process::Command;
use std::time::{Duration, Instant};

use garita_core::policy::{PathAnswer, PathSource, Reason};
use garita_core::report::{ErrorKind, Report, RunStatus};
use garita_core::verdict::Kind;
use garita_io::engine::{self, FlagPins, POLICY_TIMEOUT, PolicyRequest};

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
        let meta = fs::symlink_metadata(self.root()).unwrap();
        PolicyRequest {
            git_dir: self.root().join(".git"),
            work_tree: self.root(),
            root_id: format!("{}:{}", meta.dev(), meta.ino()),
            base: self.main(),
            person: None,
            paths: paths.iter().map(|p| (*p).to_string()).collect(),
            timeout: POLICY_TIMEOUT,
        }
    }

    fn loose(&self, oid: &str) -> PathBuf {
        self.root()
            .join(".git/objects")
            .join(&oid[..2])
            .join(&oid[2..])
    }

    /// Puts the loose object stored as `from` in the file git reads for `oid`.
    fn forge(&self, oid: &str, from: &str) {
        let at = self.loose(oid);
        fs::remove_file(&at).unwrap();
        fs::copy(self.loose(from), at).unwrap();
    }

    fn lenient_blob(&self) -> String {
        let lenient = self.root().join("lenient.yaml");
        fs::write(&lenient, LENIENT).unwrap();
        let oid = self.git(&["hash-object", "-w", "lenient.yaml"]);
        fs::remove_file(lenient).unwrap();
        oid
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
const NOT_CANONICAL: (Kind, Reason) = (Kind::Refuse, Reason::NotCanonical);
const GIT_DIR: (Kind, Reason) = (Kind::Refuse, Reason::GitDir);
const UNREADABLE: (Kind, Reason) = (Kind::Refuse, Reason::Unreadable);
const BUILT_IN: (Kind, Reason) = (Kind::Refuse, Reason::BuiltInProtected);
const NEEDS_PERSON: (Kind, Reason) = (Kind::Refuse, Reason::NeedsPerson);

#[test]
fn the_answer_names_the_tip_and_merge_base_and_each_path_in_order() {
    let f = Fixture::new(POLICY);
    let report = engine::policy(&f.request(&["src/a.rs", "docs/a.md"]));
    let policy = report.policy.clone().unwrap();
    assert_eq!(policy.schema, 1);
    assert_eq!(policy.base, f.main());
    assert_eq!(policy.person, None);
    assert_eq!(policy.merge_base.as_deref(), Some(f.main().as_str()));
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
fn pins_a_config_changed_in_the_work_tree_or_on_head_changes_no_answer() {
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
fn pins_the_tip_is_read_as_well_as_the_merge_base_and_the_stricter_holds() {
    let f = Fixture::new(POLICY);
    f.git(&["switch", "-q", "main"]);
    f.write(
        ".garita/config.yaml",
        &POLICY.replace("approvals: 0", "approvals: 1"),
    );
    f.commit("guard docs on main");
    f.git(&["switch", "-q", "feature"]);
    let a = f.ask(&["docs/a.md"]);
    assert_eq!((a[0].kind, a[0].reason), NEEDS_PERSON);
}

#[test]
fn pins_a_base_that_is_not_a_full_commit_id_is_not_run() {
    let f = Fixture::new(POLICY);
    let main = f.main();
    for base in ["main", "HEAD", &main[..12], "zz"] {
        let request = PolicyRequest {
            base: base.to_string(),
            ..f.request(&["docs/a.md"])
        };
        let report = engine::policy(&request);
        assert_eq!(report.status, RunStatus::NotRun, "{base}");
        assert!(report.policy.is_none());
    }
}

#[test]
fn pins_a_base_naming_no_commit_is_unreadable() {
    let f = Fixture::new(POLICY);
    let tree = f.git(&["rev-parse", "main^{tree}"]);
    for base in [tree, "0".repeat(40)] {
        let request = PolicyRequest {
            base,
            ..f.request(&["docs/a.md"])
        };
        let a = answers(&engine::policy(&request));
        assert_eq!((a[0].kind, a[0].reason), UNREADABLE);
    }
}

#[test]
fn pins_a_malformed_root_id_is_not_run() {
    let f = Fixture::new(POLICY);
    for root_id in ["", "1", "a:b", "1:2:3"] {
        let request = PolicyRequest {
            root_id: root_id.to_string(),
            ..f.request(&["docs/a.md"])
        };
        assert_eq!(
            engine::policy(&request).status,
            RunStatus::NotRun,
            "{root_id}"
        );
    }
}

#[test]
fn pins_the_repository_config_is_not_read() {
    let f = Fixture::new(POLICY);
    let request = f.request(&["docs/a.md"]);
    fs::write(f.root().join(".git/config"), "this is not a git config [").unwrap();
    let a = answers(&engine::policy(&request));
    assert_eq!((a[0].kind, a[0].reason), ALLOW);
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
fn row_1_a_file_with_more_links_than_paths_asked_is_refused() {
    let f = Fixture::new(POLICY);
    fs::hard_link(f.root().join("src/a.rs"), f.root().join("docs/b.md")).unwrap();
    assert_eq!(one(&f, "docs/b.md"), NOT_CANONICAL);
    let a = f.ask(&["docs/b.md", "docs/b.md"]);
    assert!(
        a.iter().all(|a| (a.kind, a.reason) == NOT_CANONICAL),
        "{a:?}"
    );
}

#[test]
fn row_1_a_root_whose_identity_changed_refuses_every_path() {
    let f = Fixture::new(POLICY);
    let request = PolicyRequest {
        root_id: "1:1".to_string(),
        ..f.request(&["docs/a.md", "docs/new.md"])
    };
    let a = answers(&engine::policy(&request));
    assert!(
        a.iter().all(|a| (a.kind, a.reason) == NOT_CANONICAL),
        "{a:?}"
    );
    let moved = f.base.join("moved");
    let request = f.request(&["docs/a.md"]);
    fs::rename(f.root(), &moved).unwrap();
    fs::create_dir_all(f.root().join("docs")).unwrap();
    fs::rename(moved.join(".git"), f.root().join(".git")).unwrap();
    let a = answers(&engine::policy(&request));
    assert_eq!((a[0].kind, a[0].reason), NOT_CANONICAL);
}

#[test]
fn row_1_a_root_reached_through_a_symbolic_link_refuses_every_path() {
    let f = Fixture::new(POLICY);
    let link = f.base.join("link");
    std::os::unix::fs::symlink(f.root(), &link).unwrap();
    let request = PolicyRequest {
        work_tree: link.clone(),
        ..f.request(&["docs/a.md"])
    };
    let a = answers(&engine::policy(&request));
    assert_eq!((a[0].kind, a[0].reason), NOT_CANONICAL);
    let request = PolicyRequest {
        work_tree: PathBuf::from("repo"),
        ..f.request(&["docs/a.md"])
    };
    let a = answers(&engine::policy(&request));
    assert_eq!((a[0].kind, a[0].reason), NOT_CANONICAL);
}

#[test]
fn row_1_every_path_of_a_hard_linked_file_takes_the_strictest_answer_among_them() {
    let f = Fixture::new(POLICY);
    fs::hard_link(f.root().join("src/a.rs"), f.root().join("docs/b.md")).unwrap();
    let a = f.ask(&["docs/b.md", "src/a.rs", "docs/a.md"]);
    assert_eq!(
        decided(&a),
        [
            ("docs/b.md", NEEDS_PERSON.0, NEEDS_PERSON.1),
            ("src/a.rs", NEEDS_PERSON.0, NEEDS_PERSON.1),
            ("docs/a.md", ALLOW.0, ALLOW.1),
        ]
    );
    assert!(a[0].needs_person);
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
fn row_3_a_loose_blob_whose_bytes_do_not_hash_to_its_id_is_unreadable() {
    let f = Fixture::new(POLICY);
    assert_eq!(one(&f, "src/a.rs"), NEEDS_PERSON);
    let config = f.git(&["rev-parse", "main:.garita/config.yaml"]);
    let lenient = f.lenient_blob();
    f.forge(&config, &lenient);
    assert_eq!(f.git(&["cat-file", "blob", &config]), LENIENT.trim_end());
    assert_eq!(one(&f, "src/a.rs"), UNREADABLE);
    assert_eq!(one(&f, "docs/a.md"), UNREADABLE);
}

#[test]
fn row_3_a_loose_subtree_whose_bytes_do_not_hash_to_its_id_is_unreadable() {
    let f = Fixture::new(POLICY);
    let subtree = f.git(&["rev-parse", "main:.garita"]);
    let lenient = f.lenient_blob();
    let forged = Command::new("git")
        .arg("-C")
        .arg(f.root())
        .arg("mktree")
        .env("GIT_CEILING_DIRECTORIES", &f.base)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .spawn()
        .and_then(|mut child| {
            use std::io::Write;
            let line = format!("100644 blob {lenient}\tconfig.yaml\n");
            child.stdin.take().unwrap().write_all(line.as_bytes())?;
            child.wait_with_output()
        })
        .unwrap();
    assert!(forged.status.success());
    let forged = String::from_utf8(forged.stdout).unwrap().trim().to_string();
    f.forge(&subtree, &forged);
    let read = f.git(&["show", "main:.garita/config.yaml"]);
    assert_eq!(read, LENIENT.trim_end());
    assert_eq!(one(&f, "src/a.rs"), UNREADABLE);
}

#[test]
fn row_3_a_forged_ancestor_cannot_move_the_merge_base_past_the_policy() {
    let f = Fixture::new(POLICY);
    let strict = f.main();
    f.git(&["switch", "-q", "main"]);
    f.git(&["rm", "-q", "-r", ".garita"]);
    f.commit("drop the policy");
    f.git(&["switch", "-q", "feature"]);
    assert_eq!(one(&f, "src/a.rs"), NEEDS_PERSON);
    let empty = f.git(&["mktree"]);
    let root = f.git(&["commit-tree", &empty, "-m", "root"]);
    let tree = f.git(&["rev-parse", &format!("{strict}^{{tree}}")]);
    let body = format!(
        "tree {tree}\nparent {root}\nauthor t <t@example.com> 0 +0000\ncommitter t <t@example.com> 0 +0000\n\nbase\n"
    );
    f.write("forged", &body);
    let forged = f.git(&["hash-object", "-t", "commit", "-w", "forged"]);
    fs::remove_file(f.root().join("forged")).unwrap();
    f.forge(&strict, &forged);
    f.git(&["update-ref", "refs/heads/feature", &root]);
    assert_eq!(f.git(&["merge-base", "feature", "main"]), root);
    assert_eq!(one(&f, "src/a.rs"), UNREADABLE);
}

#[test]
fn row_3_no_merge_base_refuses_every_path() {
    let f = Fixture::new(POLICY);
    f.git(&["switch", "-q", "--orphan", "lone"]);
    f.write("docs/a.md", "a\n");
    f.commit("lone");
    let report = engine::policy(&f.request(&["docs/a.md"]));
    assert_eq!(report.policy.as_ref().unwrap().merge_base, None);
    let a = answers(&report);
    assert_eq!((a[0].kind, a[0].reason), UNREADABLE);
}

#[test]
fn row_3_a_tip_that_declares_a_policy_the_merge_base_lacks_is_unreadable() {
    let f = Fixture::new("");
    f.git(&["switch", "-q", "main"]);
    f.write(".garita/config.yaml", POLICY);
    f.commit("adopt garita");
    f.git(&["switch", "-q", "feature"]);
    assert_eq!(one(&f, "docs/a.md"), UNREADABLE);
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
    assert!(report.policy.is_none());
    assert_eq!(POLICY_TIMEOUT, Duration::from_secs(10));
}

impl Fixture {
    fn pins(&self) -> (String, String, String) {
        let r = self.request(&[]);
        (
            r.git_dir.to_string_lossy().into_owned(),
            r.work_tree.to_string_lossy().into_owned(),
            r.root_id,
        )
    }

    /// A policy query document with garita's pins in it.
    fn document(&self, person: &str, paths: &str) -> String {
        let (git_dir, work_tree, root_id) = self.pins();
        format!(
            r#"{{"schema":1,"query":"policy","base":"{}","person":{person},"paths":{paths},"git_dir":"{git_dir}","work_tree":"{work_tree}","root_id":"{root_id}"}}"#,
            self.main()
        )
    }
}

fn from_stdin(text: &str, pins: FlagPins) -> Report {
    engine::policy_document(std::io::Cursor::new(text.as_bytes().to_vec()), pins)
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
    let report = from_stdin(&doc, FlagPins::default());
    let by_flags = engine::policy(&f.request(&["src/a.rs", "docs/a.md"]));
    assert_eq!(answers(&report), answers(&by_flags));
    let policy = report.policy.unwrap();
    assert_eq!(policy.base, f.main());
    assert_eq!(policy.person.as_deref(), Some("alice"));
    let doc = f.document("null", r#"[{"path":"docs/a.md"}]"#);
    assert_eq!(
        from_stdin(&doc, FlagPins::default()).policy.unwrap().person,
        None
    );
}

#[test]
fn rfc_7_s3_pins_may_come_from_flags_but_never_from_both_or_neither() {
    let f = Fixture::new(POLICY);
    let (git_dir, work_tree, root_id) = f.pins();
    let bare = format!(
        r#"{{"schema":1,"query":"policy","base":"{}","person":null,"paths":[{{"path":"docs/a.md"}}]}}"#,
        f.main()
    );
    let flags = FlagPins {
        git_dir: Some(git_dir.into()),
        work_tree: Some(work_tree.into()),
        root_id: Some(root_id),
    };
    assert_eq!(one_kind(&from_stdin(&bare, flags.clone())), Kind::Allow);
    usage_error(&from_stdin(&bare, FlagPins::default()));
    let doc = f.document("null", r#"[{"path":"docs/a.md"}]"#);
    usage_error(&from_stdin(
        &doc,
        FlagPins {
            git_dir: None,
            work_tree: None,
            ..flags
        },
    ));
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
    let report = from_stdin(&judge, FlagPins::default());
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
        usage_error(&from_stdin(&doc, FlagPins::default()));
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
    usage_error(&from_stdin(&padded, FlagPins::default()));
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

/// `cargo test --release -p garita-io --test engine -- --ignored --nocapture policy_bench_stale`
#[test]
#[ignore = "a benchmark; run with --release"]
fn policy_bench_stale_branch_5000_commits_behind_base() {
    use std::io::Write;
    use std::process::Stdio;

    let f = Fixture::new(POLICY);
    let mut stream = String::from(
        "commit refs/heads/main\ncommitter t <t@example.com> 1 +0000\ndata 2\nc0\nfrom refs/heads/main^0\n\n",
    );
    for i in 1..5000 {
        let msg = format!("c{i}");
        stream.push_str(&format!(
            "commit refs/heads/main\ncommitter t <t@example.com> {} +0000\ndata {}\n{msg}\n\n",
            i + 1,
            msg.len()
        ));
    }
    let mut import = Command::new("git")
        .arg("-C")
        .arg(f.root())
        .args(["fast-import", "--quiet"])
        .env("GIT_CEILING_DIRECTORIES", &f.base)
        .stdin(Stdio::piped())
        .spawn()
        .unwrap();
    import
        .stdin
        .take()
        .unwrap()
        .write_all(stream.as_bytes())
        .unwrap();
    assert!(import.wait().unwrap().success());
    assert_eq!(f.git(&["rev-list", "--count", "feature..main"]), "5000");
    let request = f.request(&["docs/a.md"]);
    let start = Instant::now();
    let report = engine::policy(&request);
    let took = start.elapsed();
    eprintln!("garita policy, merge base 5000 commits behind --base: {took:?}");
    assert_eq!(report.status, RunStatus::Pass);
    assert_eq!(answers(&report).len(), 1);
    assert!(took < Duration::from_secs(1), "{took:?}");
}
