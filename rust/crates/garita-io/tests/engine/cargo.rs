use garita_core::report::{CheckStatus, RunStatus, Severity};

use crate::support::{Repo, check, recording};

const WARN_FILE: &str = "crates/app/src/warn.rs";

/// A fake cargo that insists on JSON messages, logs where it ran, then replays a recorded run
/// with the recording's workspace placeholder replaced by the repository's real path.
fn cargo(repo: &Repo, case: &str) -> String {
    let dir = recording(&format!("cargo@1.100.0/{case}"));
    let root = std::fs::canonicalize(repo.root()).unwrap();
    let log = repo.log_path("cargo");
    repo.tool(
        "cargo",
        &format!(
            "case \" $* \" in *' --message-format=json '*) ;; *) echo 'no --message-format=json' >&2; exit 9;; esac\n\
             printf '%s|%s\\n' \"$(pwd -P)\" \"$*\" >> '{log}'\n\
             sed 's#<WORKSPACE>#{root}#g' '{d}/stdout'\n\
             cat '{d}/stderr' >&2\n\
             exit $(cat '{d}/exit_code')",
            log = log.display(),
            root = root.display(),
            d = dir.display(),
        ),
    )
}

fn cargo_repo(case: &str, extra: &str) -> Repo {
    let repo = Repo::new();
    let tool = cargo(&repo, case);
    for package in ["crates/app", "crates/lib"] {
        repo.write(&format!("{package}/Cargo.toml"), "[package]\n");
    }
    repo.write(
        WARN_FILE,
        "pub fn first(v: &Vec<u32>) -> u32 {\n    return v[0];\n}\n",
    );
    repo.stage(&["crates"]);
    repo.config(&format!(
        "schema_version: 1\nchecks:\n  clippy:\n    run: {tool} clippy --workspace -- -D warnings\n    parser: cargo\n{extra}"
    ));
    repo
}

#[test]
fn clippy_lints_denied_as_errors_fail_the_check_with_repository_paths() {
    let repo = cargo_repo("clippy-deny-warnings-lints", "");
    let out = repo.run();
    let r = &out.report;
    assert_eq!(r.status, RunStatus::Fail);
    assert_eq!(check(r, "clippy").status, CheckStatus::Fail);
    let found: Vec<_> = r
        .findings
        .iter()
        .filter(|f| f.check.as_deref() == Some("clippy"))
        .map(|f| {
            (
                f.severity,
                f.rule.as_str(),
                f.file.as_deref(),
                f.line.map(|l| l.get()),
            )
        })
        .collect();
    assert_eq!(
        found,
        [
            (
                Severity::Error,
                "clippy::needless_return",
                Some(WARN_FILE),
                Some(2)
            ),
            (Severity::Error, "clippy::ptr_arg", Some(WARN_FILE), Some(1)),
        ]
    );
    let log = repo.log("cargo");
    assert_eq!(log.len(), 1);
    assert!(
        log[0].ends_with("|clippy --workspace --message-format=json -- -D warnings"),
        "{}",
        log[0]
    );
}

#[test]
fn a_check_partitioned_by_package_maps_workspace_paths_back_to_the_repository() {
    let repo = cargo_repo(
        "clippy-in-package",
        "    partition: { by: dir, roots: ['crates/*'] }\n",
    );
    let out = repo.run();
    let r = &out.report;
    assert_eq!(repo.log("cargo").len(), 2);
    assert_eq!(check(r, "clippy").status, CheckStatus::Warn, "{r:#?}");
    let files: Vec<_> = r
        .findings
        .iter()
        .filter(|f| f.check.as_deref() == Some("clippy"))
        .filter_map(|f| f.file.as_deref())
        .collect();
    assert!(!files.is_empty());
    for file in files {
        assert!(
            [WARN_FILE, "crates/lib/src/warn.rs"].contains(&file),
            "{file}"
        );
    }
}
