use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use garita_core::report::{Report, RunStatus};
use serde_json::json;

struct Temp(PathBuf);

impl Temp {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("garita-np-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("repo")).unwrap();
        fs::create_dir_all(dir.join("bin")).unwrap();
        fs::create_dir_all(dir.join("answers")).unwrap();
        Self(fs::canonicalize(dir).unwrap())
    }

    fn repo(&self) -> PathBuf {
        self.0.join("repo")
    }

    fn write(&self, rel: &str, text: &str) {
        let path = self.repo().join(rel);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    fn git(&self, args: &[&str]) -> String {
        let out = Command::new("git")
            .arg("-C")
            .arg(self.repo())
            .args(["-c", "user.name=t", "-c", "user.email=t@example.com"])
            .args(args)
            .output()
            .unwrap();
        assert!(out.status.success(), "git {args:?}");
        String::from_utf8(out.stdout).unwrap().trim().to_string()
    }

    /// A `gh` that answers each `gh api` GET from a file under `answers`, and records each POST.
    fn fake_gh(&self) {
        let answers = self.0.join("answers");
        let posts = self.0.join("posts");
        let script = format!(
            "#!/bin/sh\nfor a; do case \"$a\" in repos/*|orgs/*) p=\"$a\";; esac; done\ncase \"$*\" in *'--method POST'*) printf '%s\\n' \"$*\" >> '{}'; printf 'HTTP/2.0 201 Created\\n\\n{{}}'; exit 0;; esac\nf='{}'/$(printf %s \"$p\" | tr '/?&=.%' '______')\nif [ -f \"$f\" ]; then cat \"$f\"; else printf 'HTTP/2.0 404 Not Found\\n\\n{{}}'; exit 1; fi\n",
            posts.display(),
            answers.display()
        );
        let gh = self.0.join("bin/gh");
        fs::write(&gh, script).unwrap();
        fs::set_permissions(&gh, fs::Permissions::from_mode(0o755)).unwrap();
    }

    fn answer(&self, path: &str, body: &serde_json::Value) {
        let name = path.replace(['/', '?', '&', '=', '.', '%'], "_");
        fs::write(
            self.0.join("answers").join(name),
            format!("HTTP/2.0 200 OK\nContent-Type: application/json\n\n{body}"),
        )
        .unwrap();
    }

    fn posts(&self) -> Vec<String> {
        fs::read_to_string(self.0.join("posts"))
            .unwrap_or_default()
            .lines()
            .map(str::to_string)
            .collect()
    }

    fn garita(&self, args: &[&str], env: &[(&str, &Path)]) -> Output {
        let path = format!(
            "{}:{}",
            self.0.join("bin").display(),
            std::env::var("PATH").unwrap_or_default()
        );
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_garita"));
        cmd.args(args).current_dir(self.repo()).env("PATH", path);
        for (k, v) in env {
            cmd.env(k, v);
        }
        cmd.output().unwrap()
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

const MAIN_POLICY: &str = "schema_version: 1\nchecks:\n  ok:\n    run: \"true\"\nrisk:\n  classes:\n    - { name: routine, approvals: 0 }\n    - { name: guarded, approvals: 1 }\n  default: routine\n  match:\n    - { paths: [\"src/auth/**\"], class: guarded }\n";

/// `origin/main` asks a person for `src/auth/**`, `origin/release` for nothing, and pull
/// request 7 deletes `src/auth/login.rs`, so only `main`'s policy fails its status.
fn setup(t: &Temp) -> String {
    t.git(&["init", "-q", "-b", "main"]);
    t.write(".garita/config.yaml", MAIN_POLICY);
    t.write("src/auth/login.rs", "fn login() {}\n");
    t.git(&["add", "-A"]);
    t.git(&["commit", "-q", "-m", "base"]);
    t.git(&[
        "remote",
        "add",
        "origin",
        "https://github.com/acme/widgets.git",
    ]);
    t.git(&["update-ref", "refs/remotes/origin/main", "HEAD"]);
    t.write(
        ".garita/config.yaml",
        &MAIN_POLICY.replace("approvals: 1", "approvals: 0"),
    );
    t.git(&["commit", "-q", "-am", "release asks no one"]);
    t.git(&["update-ref", "refs/remotes/origin/release", "HEAD"]);
    t.git(&["reset", "-q", "--hard", "origin/main"]);
    t.git(&["checkout", "-q", "-b", "feature"]);
    t.git(&["rm", "-q", "src/auth/login.rs"]);
    t.git(&["commit", "-q", "-m", "delete"]);
    let head = t.git(&["rev-parse", "HEAD"]);
    t.git(&["checkout", "-q", "main"]);
    t.fake_gh();
    t.answer(
        "repos/acme/widgets/pulls/7",
        &json!({
            "number": 7,
            "user": { "id": 101, "login": "author", "type": "User" },
            "head": { "sha": head, "ref": "feature", "repo": { "full_name": "acme/widgets" } },
            "base": { "ref": "release", "repo": { "full_name": "acme/widgets" } },
        }),
    );
    head
}

fn report(out: &Output) -> Report {
    serde_json::from_slice(&out.stdout)
        .unwrap_or_else(|e| panic!("{e}: {}", String::from_utf8_lossy(&out.stdout)))
}

#[test]
fn a_payload_naming_another_base_changes_nothing() {
    let t = Temp::new("payload");
    let head = setup(&t);
    let args = [
        "needs-person",
        "--pr",
        "7",
        "--target",
        "origin/main",
        "--post",
    ];

    let plain = t.garita(&args, &[]);

    let payload = t.0.join("event.json");
    let event = json!({
        "action": "submitted",
        "pull_request": {
            "number": 7,
            "head": { "sha": head, "ref": "feature" },
            "base": { "ref": "release", "sha": t.git(&["rev-parse", "origin/release"]) },
        },
        "workflow_run": { "head_branch": "release", "pull_requests": [{ "base": { "ref": "release" } }] },
    });
    fs::write(&payload, event.to_string()).unwrap();
    let release = Path::new("release");
    let with_payload = t.garita(
        &args,
        &[
            ("GITHUB_EVENT_PATH", payload.as_path()),
            ("GITHUB_EVENT_NAME", Path::new("pull_request_review")),
            ("GITHUB_BASE_REF", release),
            ("GITHUB_REF", Path::new("refs/heads/release")),
        ],
    );

    assert_eq!(plain.stdout, with_payload.stdout);
    let r = report(&with_payload);
    assert_eq!(r.status, RunStatus::Fail, "{r:#?}");
    let rules: Vec<&str> = r.findings.iter().map(|f| f.rule.as_str()).collect();
    assert_eq!(
        rules,
        ["needs-person/base-differs", "needs-person/old-path"]
    );
    assert!(r.findings[0].message.contains("against `main`"));

    let posts = t.posts();
    assert_eq!(posts.len(), 2, "{posts:?}");
    for post in &posts {
        assert!(
            post.contains(&format!("repos/acme/widgets/statuses/{head}")),
            "{post}"
        );
        assert!(post.contains("--raw-field state=failure"), "{post}");
        assert!(
            post.contains("--raw-field context=garita/needs-person"),
            "{post}"
        );
    }
}

#[test]
fn without_post_garita_posts_nothing() {
    let t = Temp::new("dry");
    setup(&t);
    let out = t.garita(
        &["needs-person", "--pr", "7", "--target", "origin/main"],
        &[],
    );
    assert_eq!(report(&out).status, RunStatus::Fail);
    assert_eq!(out.status.code(), Some(1));
    assert!(t.posts().is_empty());
}
