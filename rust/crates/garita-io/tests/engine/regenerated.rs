use std::ffi::OsStr;
use std::fs;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use garita_core::report::{CheckStatus, Finding, Report, RunStatus, Severity, Trigger};

use crate::support::{Repo, check, rules};

const CONTRACT: &str = "rust/crates/garita-core/tests/contract";
const SUMS: &str = "rust/crates/garita-core/tests/contract/SHA256SUMS";

fn source_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..")
}

/// The working files, the index's bytes, `git status` and `git ls-files -s`.
type State = (Vec<(PathBuf, Vec<u8>)>, Vec<u8>, Vec<u8>, Vec<u8>);

/// Every working file's bytes (a symlink's target), the index and git's own view, without
/// letting git refresh the index.
fn state(repo: &Repo) -> State {
    fn walk(dir: &Path, rel: &Path, out: &mut Vec<(PathBuf, Vec<u8>)>) {
        let mut entries: Vec<_> = fs::read_dir(dir).unwrap().flatten().collect();
        entries.sort_by_key(fs::DirEntry::file_name);
        for entry in entries {
            let name = entry.file_name();
            let rel = rel.join(&name);
            if rel == Path::new(".git") || rel == Path::new(".garita/receipts") {
                continue;
            }
            let meta = fs::symlink_metadata(entry.path()).unwrap();
            if meta.file_type().is_symlink() {
                let target = fs::read_link(entry.path()).unwrap();
                out.push((rel, target.into_os_string().as_bytes().to_vec()));
            } else if meta.is_dir() {
                walk(&entry.path(), &rel, out);
            } else {
                let mut bytes = fs::read(entry.path()).unwrap();
                bytes.extend(meta.permissions().mode().to_le_bytes());
                out.push((rel, bytes));
            }
        }
    }
    let raw = |args: &[&str]| {
        let out = Command::new("git")
            .arg("--no-optional-locks")
            .arg("-C")
            .arg(repo.root())
            .args(args)
            .output()
            .unwrap();
        assert!(out.status.success(), "git {args:?}");
        out.stdout
    };
    let mut files = Vec::new();
    walk(&repo.root(), Path::new(""), &mut files);
    let index = fs::read(repo.root().join(".git/index")).unwrap_or_default();
    let status = raw(&["status", "--porcelain=v1", "-z", "--untracked-files=all"]);
    let staged = raw(&["ls-files", "-s", "-z"]);
    (files, index, status, staged)
}

/// Runs the named checks at `trigger`, asserting the working tree and index are unchanged.
fn run(repo: &Repo, trigger: Trigger, names: &[&str]) -> Report {
    let before = state(repo);
    let report = repo.run_named(trigger, names).report;
    assert!(
        before == state(repo),
        "the run changed the working tree or index"
    );
    report
}

fn of<'a>(report: &'a Report, rule: &str) -> Vec<&'a Finding> {
    report.findings.iter().filter(|f| f.rule == rule).collect()
}

fn one<'a>(report: &'a Report, rule: &str) -> &'a Finding {
    let found = of(report, rule);
    assert_eq!(found.len(), 1, "{rule} in {report:#?}");
    found[0]
}

fn json(finding: &Finding) -> serde_json::Value {
    serde_json::to_value(finding).unwrap()
}

/// A repository holding garita's own config and the vendored contract, committed.
fn contract_repo() -> Repo {
    let repo = Repo::new();
    let config = fs::read_to_string(source_root().join(".garita/config.yaml")).unwrap();
    repo.config(&config);
    let from = source_root().join(CONTRACT);
    for entry in fs::read_dir(&from).unwrap().flatten() {
        let path = entry.path();
        if path.is_file() {
            let name = entry.file_name().into_string().unwrap();
            let text = fs::read_to_string(&path).unwrap();
            repo.write(&format!("{CONTRACT}/{name}"), &text);
        }
    }
    repo.commit_all("contract");
    repo
}

fn contract_sums(repo: &Repo) -> Report {
    run(repo, Trigger::Ci, &["contract-sums"])
}

#[test]
fn contract_sums_passes_on_the_committed_contract() {
    let repo = contract_repo();
    let report = contract_sums(&repo);
    let entry = check(&report, "contract-sums");
    assert_eq!(entry.status, CheckStatus::Pass, "{report:#?}");
    assert_eq!(entry.examined.get("files"), Some(&1));
    assert!(
        rules(&report, "contract-sums")
            .iter()
            .all(|r| !r.starts_with("regenerated/") || *r == "regenerated/outside-paths"),
        "{report:#?}"
    );
}

#[test]
fn contract_sums_fails_on_a_hand_edited_sha256sums() {
    let repo = contract_repo();
    let sums = fs::read_to_string(repo.root().join(SUMS)).unwrap();
    let edited = sums.replacen(&sums[..4], "0000", 1);
    repo.write(SUMS, &edited);
    repo.commit_all("hand edit");
    let report = contract_sums(&repo);
    assert_eq!(check(&report, "contract-sums").status, CheckStatus::Fail);
    let f = one(&report, "regenerated/differs");
    assert_eq!(f.severity, Severity::Error);
    assert_eq!(f.file.as_deref(), Some(SUMS));
    assert!(f.message.contains("1 line changed"), "{}", f.message);
    let config = garita_core::config::Config::parse(
        &fs::read_to_string(repo.root().join(".garita/config.yaml")).unwrap(),
    )
    .unwrap();
    assert!(config.check("contract-sums").is_some());
    let v = json(f);
    assert_eq!(v["fix_argv"][0], "sh", "{v}");
    assert_eq!(v["fix_argv"][1], "-c", "{v}");
    let repro: Vec<&str> = v["repro_argv"]
        .as_array()
        .unwrap()
        .iter()
        .map(|a| a.as_str().unwrap())
        .collect();
    assert_eq!(
        repro,
        ["garita", "run", "--trigger", "ci", "contract-sums"],
        "{v}"
    );
    assert_eq!(report.status, RunStatus::Fail);
}

#[test]
fn contract_sums_fails_when_a_schemas_checksum_line_is_deleted() {
    let repo = contract_repo();
    let sums = fs::read_to_string(repo.root().join(SUMS)).unwrap();
    let kept: String = sums
        .lines()
        .filter(|l| !l.ends_with("finding.schema.json"))
        .map(|l| format!("{l}\n"))
        .collect();
    assert_ne!(kept, sums);
    repo.write(SUMS, &kept);
    repo.commit_all("drop a line");
    let report = contract_sums(&repo);
    assert_eq!(check(&report, "contract-sums").status, CheckStatus::Fail);
    let f = one(&report, "regenerated/differs");
    assert_eq!(f.file.as_deref(), Some(SUMS));
}

#[test]
fn contract_sums_passes_when_a_schema_change_is_regenerated() {
    let repo = contract_repo();
    let schema = format!("{CONTRACT}/finding.schema.json");
    let text = fs::read_to_string(repo.root().join(&schema)).unwrap();
    repo.write(&schema, &text.replace("\"Finding\"", "\"A finding\""));
    let out = Command::new("sh")
        .arg("-c")
        .arg("sha256sum -- *.schema.json > SHA256SUMS")
        .current_dir(repo.root().join(CONTRACT))
        .status()
        .unwrap();
    assert!(out.success());
    repo.commit_all("schema and sums");
    let report = contract_sums(&repo);
    assert_eq!(
        check(&report, "contract-sums").status,
        CheckStatus::Pass,
        "{report:#?}"
    );
}

#[test]
fn a_stale_file_fixed_only_in_the_working_tree_still_fails() {
    let repo = contract_repo();
    let sums = fs::read_to_string(repo.root().join(SUMS)).unwrap();
    repo.write(SUMS, &format!("{sums}extra\n"));
    repo.commit_all("stale");
    repo.write(SUMS, &sums);
    let report = contract_sums(&repo);
    assert_eq!(check(&report, "contract-sums").status, CheckStatus::Fail);
    one(&report, "regenerated/differs");
}

/// A repository with `input.txt`, `gen/out.txt` copied from it, and `config` committed.
fn generated(config: &str) -> Repo {
    let repo = Repo::new();
    repo.config(config);
    repo.write("input.txt", "one\ntwo\n");
    repo.write("gen/out.txt", "one\ntwo\n");
    repo.commit_all("base");
    repo
}

fn regen(generate: &str, rest: &str) -> String {
    format!(
        "schema_version: 1\nchecks:\n  gen:\n    builtin: regenerated\n    generate: {generate}\n    paths: [\"gen/**\"]\n{rest}"
    )
}

const COPY: &str = "[sh, -c, \"mkdir -p gen && cp input.txt gen/out.txt\"]";

#[test]
fn a_file_the_generator_writes_and_is_not_committed_is_missing() {
    let repo = generated(&regen(
        "[sh, -c, \"mkdir -p gen && cp input.txt gen/out.txt && echo b > gen/b.txt\"]",
        "",
    ));
    let report = run(&repo, Trigger::Ci, &["gen"]);
    let f = one(&report, "regenerated/missing");
    assert_eq!(f.file.as_deref(), Some("gen/b.txt"));
    assert_eq!(f.severity, Severity::Error);
    assert!(json(f)["repro_argv"].is_array());
    assert_eq!(check(&report, "gen").status, CheckStatus::Fail);
    assert_eq!(check(&report, "gen").examined.get("files"), Some(&2));
}

#[test]
fn a_committed_file_the_generator_no_longer_writes_is_extra() {
    let repo = generated(&regen(COPY, ""));
    repo.write("gen/old.txt", "old\n");
    repo.commit_all("old");
    let report = run(&repo, Trigger::Ci, &["gen"]);
    let f = one(&report, "regenerated/extra");
    assert_eq!(f.file.as_deref(), Some("gen/old.txt"));
    assert_eq!(check(&report, "gen").status, CheckStatus::Fail);
}

#[test]
fn a_generator_that_only_updates_what_exists_cannot_keep_a_stale_file() {
    let repo = generated(&regen("[sh, -c, \"test ! -e gen/out.txt\"]", ""));
    let report = run(&repo, Trigger::Ci, &["gen"]);
    one(&report, "regenerated/extra");
}

#[test]
fn a_generator_that_exits_non_zero_fails() {
    let repo = generated(&regen("[sh, -c, \"echo broke >&2; exit 3\"]", ""));
    let report = run(&repo, Trigger::Ci, &["gen"]);
    let f = one(&report, "regenerated/generator-failed");
    assert_eq!(f.severity, Severity::Error);
    assert!(f.message.contains('3'), "{}", f.message);
    assert_eq!(check(&report, "gen").status, CheckStatus::Fail);
}

#[test]
fn a_generator_that_cannot_start_is_not_run() {
    let repo = generated(&regen("[/nonexistent/generator]", ""));
    let report = run(&repo, Trigger::Ci, &["gen"]);
    assert_eq!(check(&report, "gen").status, CheckStatus::NotRun);
    assert_eq!(report.status, RunStatus::NotRun);
}

#[test]
fn paths_that_match_nothing_on_either_side_are_a_no_op_never_a_pass() {
    let repo = generated(
        "schema_version: 1\nchecks:\n  gen:\n    builtin: regenerated\n    generate: [\"true\"]\n    paths: [\"nothing/**\"]\n",
    );
    let report = run(&repo, Trigger::Ci, &["gen"]);
    assert_ne!(check(&report, "gen").status, CheckStatus::Pass);
    one(&report, "no-op");
}

#[test]
fn changes_outside_paths_are_listed_and_do_not_fail_the_check() {
    let repo = generated(&regen(
        "[sh, -c, \"cp input.txt gen/out.txt && echo x > stray.txt && echo y >> input.txt && rm .gitignore\"]",
        "",
    ));
    let report = run(&repo, Trigger::Ci, &["gen"]);
    assert_eq!(
        check(&report, "gen").status,
        CheckStatus::Pass,
        "{report:#?}"
    );
    let f = one(&report, "regenerated/outside-paths");
    assert_eq!(f.severity, Severity::Info);
    for name in ["stray.txt", "input.txt", ".gitignore"] {
        assert!(f.message.contains(name), "{}", f.message);
    }
    assert!(!repo.root().join("stray.txt").exists());
}

#[test]
fn a_same_length_edit_outside_paths_is_listed() {
    let repo = generated(&regen(
        "[sh, -c, \"cp input.txt gen/out.txt && printf 'one\\\\ntwX\\\\n' > input.txt\"]",
        "",
    ));
    let report = run(&repo, Trigger::Ci, &["gen"]);
    let f = one(&report, "regenerated/outside-paths");
    assert!(f.message.contains("changed `input.txt`"), "{}", f.message);
}

const OVER_CAP: u64 = garita_core::regenerate::MAX_FILE_BYTES + 1;

/// A sparse file of `OVER_CAP` zero bytes, cheap to write.
fn sparse(path: &Path) {
    let file = fs::File::create(path).unwrap();
    file.set_len(OVER_CAP).unwrap();
}

fn assert_too_large(report: &Report, path: &str) {
    assert_eq!(
        check(report, "gen").status,
        CheckStatus::NotRun,
        "{report:#?}"
    );
    let f = one(report, "regenerated/too-large");
    assert_eq!(f.file.as_deref(), Some(path));
    assert_eq!(f.severity, Severity::Error);
    assert!(f.message.contains(&OVER_CAP.to_string()), "{}", f.message);
    assert!(f.repro_argv.is_some(), "{f:#?}");
    assert!(f.fix_argv.is_none(), "{f:#?}");
}

#[test]
fn a_committed_blob_over_the_size_cap_is_not_run_with_a_finding() {
    let repo = generated(&regen(COPY, ""));
    sparse(&repo.root().join("big.bin"));
    repo.commit_all("big");
    let report = run(&repo, Trigger::Ci, &["gen"]);
    assert_too_large(&report, "big.bin");
}

#[test]
fn a_generated_file_over_the_size_cap_is_not_run_with_a_finding() {
    let generate = format!(
        "[sh, -c, \"mkdir -p gen && dd if=/dev/zero of=gen/out.txt bs=1 count=0 seek={OVER_CAP} 2>/dev/null\"]"
    );
    let repo = generated(&regen(&generate, ""));
    let report = run(&repo, Trigger::Ci, &["gen"]);
    assert_too_large(&report, "gen/out.txt");
}

#[test]
fn the_commit_trigger_judges_the_index_not_the_working_tree() {
    let repo = generated(&regen(COPY, "    on: [commit]\n"));
    repo.write("input.txt", "one\ntwo\nthree\n");
    repo.write("gen/out.txt", "one\ntwo\nthree\n");
    repo.stage(&["input.txt"]);
    let report = run(&repo, Trigger::Commit, &["gen"]);
    one(&report, "regenerated/differs");
    repo.stage(&["gen/out.txt"]);
    repo.write("gen/out.txt", "stale\n");
    let report = run(&repo, Trigger::Commit, &["gen"]);
    assert_eq!(
        check(&report, "gen").status,
        CheckStatus::Pass,
        "{report:#?}"
    );
}

#[test]
fn an_untracked_file_under_paths_is_not_seen() {
    let repo = generated(&regen(COPY, ""));
    repo.write("gen/untracked.txt", "u\n");
    let report = run(&repo, Trigger::Ci, &["gen"]);
    assert_eq!(
        check(&report, "gen").status,
        CheckStatus::Pass,
        "{report:#?}"
    );
}

#[test]
fn the_extracted_tree_keeps_symlinks_and_executable_bits() {
    let repo = generated(&regen(
        "[sh, -c, \"test -L link && test -x tool.sh && test ! -L input.txt && readlink link > gen/out.txt\"]",
        "",
    ));
    std::os::unix::fs::symlink("input.txt", repo.root().join("link")).unwrap();
    repo.write("tool.sh", "#!/bin/sh\n");
    fs::set_permissions(
        repo.root().join("tool.sh"),
        fs::Permissions::from_mode(0o755),
    )
    .unwrap();
    repo.write("gen/out.txt", "input.txt\n");
    repo.commit_all("link");
    let report = run(&repo, Trigger::Ci, &["gen"]);
    assert_eq!(
        check(&report, "gen").status,
        CheckStatus::Pass,
        "{report:#?}"
    );
}

#[test]
fn a_generated_symlink_to_an_outside_file_is_deleted_as_a_link_not_followed() {
    let repo = Repo::new();
    let victim = repo.base().join("victim.txt");
    fs::write(&victim, "keep me\n").unwrap();
    let target = victim.to_str().unwrap();
    repo.config(&format!(
        "schema_version: 1\nchecks:\n  gen:\n    builtin: regenerated\n    generate: [ln, -s, \"{target}\", link]\n    paths: [link]\n"
    ));
    std::os::unix::fs::symlink(&victim, repo.root().join("link")).unwrap();
    repo.commit_all("link");
    let report = run(&repo, Trigger::Ci, &["gen"]);
    assert_eq!(
        check(&report, "gen").status,
        CheckStatus::Pass,
        "{report:#?}"
    );
    assert_eq!(fs::read_to_string(&victim).unwrap(), "keep me\n");
    repo.git(&["rm", "-q", "--cached", "link"]);
    fs::remove_file(repo.root().join("link")).unwrap();
    std::os::unix::fs::symlink("elsewhere", repo.root().join("link")).unwrap();
    repo.commit_all("relink");
    let report = run(&repo, Trigger::Ci, &["gen"]);
    let f = one(&report, "regenerated/differs");
    assert_eq!(f.file.as_deref(), Some("link"));
    assert_eq!(fs::read_to_string(&victim).unwrap(), "keep me\n");
}

#[test]
fn a_submodule_entry_is_not_written_and_is_named() {
    let repo = generated(&regen(COPY, ""));
    let head = repo.git(&["rev-parse", "HEAD"]);
    let info = format!("160000,{},vendor/sub", head.trim());
    repo.git(&["update-index", "--add", "--cacheinfo", &info]);
    repo.git(&["commit", "-q", "-m", "submodule"]);
    let report = run(&repo, Trigger::Ci, &["gen"]);
    let f = one(&report, "regenerated/submodule-skipped");
    assert_eq!(f.severity, Severity::Info);
    assert_eq!(f.file.as_deref(), Some("vendor/sub"));
    assert_eq!(
        check(&report, "gen").status,
        CheckStatus::Pass,
        "{report:#?}"
    );
}

/// Runs git with `input` on stdin and returns its stdout.
fn git_with_input(repo: &Repo, args: &[&str], input: &[u8]) -> Vec<u8> {
    let mut child = Command::new("git")
        .arg("-C")
        .arg(repo.root())
        .args(["-c", "user.name=t", "-c", "user.email=t@example.com"])
        .args(args)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    std::io::Write::write_all(child.stdin.as_mut().unwrap(), input).unwrap();
    let out = child.wait_with_output().unwrap();
    assert!(out.status.success(), "git {args:?}");
    out.stdout
}

/// Commits `files` through the index alone, so a name the filesystem would refuse still
/// reaches the tree; the working tree is left without them.
fn commit_entries(repo: &Repo, files: &[(&[u8], &[u8])], message: &str) {
    let mut info = Vec::new();
    for (path, content) in files {
        let oid = git_with_input(repo, &["hash-object", "-w", "--stdin"], content);
        info.extend(format!("100644 {}\t", String::from_utf8(oid).unwrap().trim()).bytes());
        info.extend_from_slice(path);
        info.push(0);
    }
    git_with_input(
        repo,
        &["update-index", "--add", "-z", "--index-info"],
        &info,
    );
    repo.git(&["commit", "-q", "-m", message]);
}

/// A fresh directory where the extracted tree would go.
fn probe_dir() -> PathBuf {
    let dir = std::env::temp_dir().join(format!("garita-probe-{}", ulid::Ulid::generate()));
    fs::create_dir(&dir).unwrap();
    dir
}

/// Whether the filesystem the tree is extracted to takes `name` as a file name.
fn takes_name(name: &[u8]) -> bool {
    let dir = probe_dir();
    let ok = fs::write(dir.join(OsStr::from_bytes(name)), b"").is_ok();
    fs::remove_dir_all(&dir).unwrap();
    ok
}

/// Whether the filesystem the tree is extracted to treats `a` and `b` as one name.
fn folds(a: &[u8], b: &[u8]) -> bool {
    let dir = probe_dir();
    fs::write(dir.join(OsStr::from_bytes(a)), b"").unwrap();
    let same = fs::symlink_metadata(dir.join(OsStr::from_bytes(b))).is_ok();
    fs::remove_dir_all(&dir).unwrap();
    same
}

/// The check could not extract the tree faithfully and says which path.
fn assert_refused(report: &Report, names: &[&str]) {
    assert_eq!(
        check(report, "gen").status,
        CheckStatus::NotRun,
        "{report:#?}"
    );
    assert_eq!(report.status, RunStatus::NotRun);
    let error = report.error.as_deref().unwrap_or_default();
    assert!(
        error.contains("the filesystem would not hold") && names.iter().any(|n| error.contains(n)),
        "{error}"
    );
}

/// The check compared every path of the tree and found nothing outside `paths` changed.
fn assert_compared(report: &Report) {
    assert_eq!(
        check(report, "gen").status,
        CheckStatus::Pass,
        "{report:#?}"
    );
    assert!(
        of(report, "regenerated/outside-paths").is_empty(),
        "{report:#?}"
    );
}

#[test]
fn non_utf8_paths_are_written_and_compared_as_bytes() {
    let repo = Repo::new();
    let tool = repo.tool(
        "gen",
        "cp input.txt gen/out.txt && cp input.txt \"$(printf 'gen/\\376.txt')\"",
    );
    repo.config(&regen(&format!("[\"{tool}\"]"), ""));
    repo.write("input.txt", "one\ntwo\n");
    repo.write("gen/out.txt", "one\ntwo\n");
    repo.commit_all("base");
    let odd: &[(&[u8], &[u8])] = &[
        (b"data\xff.bin", b"\x00\xff"),
        (b"gen/\xfe.txt", b"one\ntwo\n"),
    ];
    commit_entries(&repo, odd, "odd names");
    let report = run(&repo, Trigger::Ci, &["gen"]);
    if !takes_name(b"probe-\xff") {
        return assert_refused(&report, &["data\u{fffd}.bin"]);
    }
    assert_compared(&report);
    commit_entries(&repo, &[(b"gen/\xfe.txt", b"edited\n")], "edit");
    let report = run(&repo, Trigger::Ci, &["gen"]);
    let f = one(&report, "regenerated/differs");
    assert_eq!(f.file.as_deref(), Some("gen/\u{fffd}.txt"));
}

#[test]
fn file_names_that_differ_only_in_case_fail_closed_where_the_filesystem_folds_case() {
    let repo = generated(&regen(COPY, ""));
    let pair: &[(&[u8], &[u8])] = &[(b"A.json", b"{}\n"), (b"a.json", b"[]\n")];
    commit_entries(&repo, pair, "case pair");
    let report = run(&repo, Trigger::Ci, &["gen"]);
    if folds(b"Probe.json", b"probe.json") {
        assert_refused(&report, &["A.json", "a.json"]);
    } else {
        assert_compared(&report);
    }
}

#[test]
fn directories_that_differ_only_in_case_fail_closed_where_the_filesystem_folds_case() {
    let repo = generated(&regen(COPY, ""));
    let pair: &[(&[u8], &[u8])] = &[(b"D/x.txt", b"x\n"), (b"d/y.txt", b"y\n")];
    commit_entries(&repo, pair, "case directories");
    let report = run(&repo, Trigger::Ci, &["gen"]);
    if folds(b"Probe", b"probe") {
        assert_refused(&report, &["D/y.txt", "d/y.txt"]);
    } else {
        assert_compared(&report);
    }
}

#[test]
fn names_that_differ_only_in_unicode_normalization_fail_closed_where_the_filesystem_folds_them() {
    let repo = generated(&regen(COPY, ""));
    let nfc = "\u{e9}.txt".as_bytes();
    let nfd = "e\u{301}.txt".as_bytes();
    commit_entries(&repo, &[(nfc, b"nfc\n"), (nfd, b"nfd\n")], "two forms");
    let report = run(&repo, Trigger::Ci, &["gen"]);
    if folds("probe-\u{e9}".as_bytes(), "probe-e\u{301}".as_bytes()) {
        assert_refused(&report, &["\u{e9}.txt", "e\u{301}.txt"]);
    } else {
        assert_compared(&report);
    }
}

#[test]
fn blobs_are_written_as_stored_whatever_the_attributes_say() {
    let repo = generated(&regen(COPY, ""));
    repo.write(".gitattributes", "* text=auto eol=crlf\n");
    repo.commit_all("attributes");
    let report = run(&repo, Trigger::Ci, &["gen"]);
    assert_eq!(
        check(&report, "gen").status,
        CheckStatus::Pass,
        "{report:#?}"
    );
}

#[test]
fn a_generator_writing_crlf_differs_from_a_committed_lf_file() {
    let repo = Repo::new();
    let tool = repo.tool("gen", "printf 'one\\r\\ntwo\\r\\n' > gen/out.txt");
    repo.config(&regen(&format!("[\"{tool}\"]"), ""));
    repo.write("gen/out.txt", "one\ntwo\n");
    repo.commit_all("base");
    let report = run(&repo, Trigger::Ci, &["gen"]);
    one(&report, "regenerated/differs");
}

#[test]
fn textconv_diff_and_filter_drivers_in_the_repository_never_run() {
    let repo = generated(&regen(COPY, ""));
    let marker = repo.base().join("driver-ran");
    let driver = repo.tool(
        "driver",
        &format!("touch '{}'\necho same", marker.display()),
    );
    for (key, value) in [
        ("diff.evil.textconv", driver.as_str()),
        ("diff.evil.command", driver.as_str()),
        ("filter.evil.smudge", driver.as_str()),
        ("filter.evil.clean", "cat"),
        ("diff.external", driver.as_str()),
    ] {
        repo.git(&["config", key, value]);
    }
    repo.write(".gitattributes", "* diff=evil filter=evil\n");
    repo.write("gen/out.txt", "hand edit\n");
    repo.commit_all("drivers");
    let _ = fs::remove_file(&marker);
    let report = run(&repo, Trigger::Ci, &["gen"]);
    one(&report, "regenerated/differs");
    assert!(!marker.exists(), "a repository driver ran");
}

/// A generator that records its working directory to `<base>/pwd`, then runs `then`.
fn logging(repo: &Repo, then: &str) -> String {
    let log = repo.base().join("pwd");
    format!("[sh, -c, \"pwd > '{}'; {then}\"]", log.display())
}

fn logged_dir(repo: &Repo) -> PathBuf {
    PathBuf::from(fs::read_to_string(repo.base().join("pwd")).unwrap().trim())
}

#[test]
fn the_directory_lies_outside_the_repository_has_no_git_and_is_removed() {
    let repo = Repo::new();
    let config = regen(
        &logging(
            &repo,
            "test ! -e .git && ! git rev-parse --git-dir 2>/dev/null && cp input.txt gen/out.txt && mkdir gen/locked && chmod 000 gen/locked",
        ),
        "",
    );
    repo.config(&config);
    repo.write("input.txt", "one\ntwo\n");
    repo.write("gen/out.txt", "one\ntwo\n");
    repo.commit_all("base");
    let report = run(&repo, Trigger::Ci, &["gen"]);
    assert_ne!(
        check(&report, "gen").status,
        CheckStatus::Pass,
        "{report:#?}"
    );
    let dir = logged_dir(&repo);
    assert!(!dir.starts_with(repo.root()), "{}", dir.display());
    assert!(!dir.exists(), "{} was left behind", dir.display());
}

#[test]
fn a_generator_that_needs_git_fails() {
    let repo = generated(&regen("[git, rev-parse, --show-toplevel]", ""));
    let report = run(&repo, Trigger::Ci, &["gen"]);
    one(&report, "regenerated/generator-failed");
}

#[test]
fn a_generator_past_its_timeout_is_killed_and_its_directory_removed() {
    let repo = Repo::new();
    let config = regen(
        &logging(&repo, "sleep 60"),
        "    budget: { duration: 200ms }\ntimeout: { factor: 2 }\n",
    );
    repo.config(&config);
    repo.write("gen/out.txt", "x\n");
    repo.commit_all("base");
    let started = Instant::now();
    let report = run(&repo, Trigger::Ci, &["gen"]);
    assert!(started.elapsed() < Duration::from_secs(20));
    one(&report, "crash");
    assert!(of(&report, "regenerated/extra").is_empty(), "{report:#?}");
    assert_ne!(check(&report, "gen").status, CheckStatus::Pass);
    let dir = logged_dir(&repo);
    assert!(!dir.exists(), "{} was left behind", dir.display());
}

#[test]
fn the_generator_gets_an_allowlisted_environment() {
    let repo = Repo::new();
    let log = repo.base().join("env");
    let config = regen(
        &format!(
            "[sh, -c, \"env > '{}'; cp input.txt gen/out.txt\"]",
            log.display()
        ),
        "    env: [CARGO_PKG_VERSION]\n",
    );
    repo.config(&config);
    repo.write("input.txt", "one\n");
    repo.write("gen/out.txt", "one\n");
    repo.commit_all("base");
    let report = run(&repo, Trigger::Ci, &["gen"]);
    assert_eq!(
        check(&report, "gen").status,
        CheckStatus::Pass,
        "{report:#?}"
    );
    let env = fs::read_to_string(&log).unwrap();
    let var = |name: &str| {
        env.lines()
            .find_map(|l| l.strip_prefix(&format!("{name}=")))
            .map(str::to_string)
    };
    assert!(var("PATH").is_some());
    assert!(var("CARGO_PKG_VERSION").is_some());
    assert_eq!(var("CARGO_PKG_NAME"), None, "{env}");
    assert_eq!(var("CARGO_MANIFEST_DIR"), None, "{env}");
    let home = PathBuf::from(var("HOME").unwrap());
    assert!(!home.exists(), "HOME {} was left behind", home.display());
    assert!(!home.starts_with(repo.root()));
    let ceiling = var("GIT_CEILING_DIRECTORIES").unwrap();
    assert!(!ceiling.is_empty());
}

#[test]
fn a_path_that_would_escape_the_directory_is_refused() {
    let repo = generated(&regen(COPY, ""));
    let blob = repo.git(&["hash-object", "-w", "--", "input.txt"]);
    let blob = blob.trim();
    let mktree = |entries: &str| {
        let mut child = Command::new("git")
            .arg("-C")
            .arg(repo.root())
            .arg("mktree")
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        std::io::Write::write_all(child.stdin.as_mut().unwrap(), entries.as_bytes()).unwrap();
        let out = child.wait_with_output().unwrap();
        String::from_utf8(out.stdout).unwrap().trim().to_string()
    };
    let name = format!("escaped-{}.txt", ulid::Ulid::generate());
    let inner = mktree(&format!("100644 blob {blob}\t{name}\n"));
    let inner = mktree(&format!("040000 tree {inner}\t..\n"));
    let head_tree = repo.git(&["rev-parse", "HEAD^{tree}"]);
    let listing = repo.git(&["ls-tree", head_tree.trim()]);
    let outer = mktree(&format!("{listing}040000 tree {inner}\t..\n"));
    let commit = repo.git(&["commit-tree", &outer, "-p", "HEAD", "-m", "escape"]);
    repo.git(&["update-ref", "HEAD", commit.trim()]);
    let report = repo.run_named(Trigger::Ci, &["gen"]).report;
    assert_eq!(
        check(&report, "gen").status,
        CheckStatus::NotRun,
        "{report:#?}"
    );
    let parent = std::env::temp_dir();
    assert!(!parent.join(&name).exists());
}

const POLICY: &str = "risk:\n  classes:\n    - { name: core }\n";

#[test]
fn a_required_check_uses_the_merge_bases_generator_and_paths() {
    let repo = Repo::new();
    repo.config(&format!(
        "schema_version: 1\n{POLICY}checks:\n  gen:\n    builtin: regenerated\n    generate: {COPY}\n    paths: [\"gen/**\"]\n    on: [ci]\n"
    ));
    repo.write("input.txt", "one\n");
    repo.write("gen/out.txt", "one\n");
    repo.commit_all("base");
    repo.git(&["switch", "-q", "-c", "feature"]);
    repo.config(&format!(
        "schema_version: 1\n{POLICY}checks:\n  gen:\n    builtin: regenerated\n    generate: [\"true\"]\n    paths: [\"nothing\"]\n    on: [ci]\n"
    ));
    repo.write("gen/out.txt", "hand edit\n");
    repo.commit_all("head");
    let mut request = repo.request(Trigger::Ci);
    request.base = Some("main".to_string());
    let report = repo.run_request(&request).report;
    let f = one(&report, "regenerated/differs");
    assert_eq!(f.file.as_deref(), Some("gen/out.txt"));
    assert_eq!(report.status, RunStatus::Fail);
}

#[test]
fn a_regenerated_check_runs_when_its_trigger_runs_whatever_the_change_touched() {
    let repo = generated(&regen(COPY, "    on: [ci]\n"));
    repo.write("gen/out.txt", "hand edit\n");
    repo.commit_all("edit");
    let report = run(&repo, Trigger::Ci, &[]);
    one(&report, "regenerated/differs");
    assert_eq!(check(&report, "gen").status, CheckStatus::Fail);
}

#[test]
fn an_advisory_regenerated_check_only_warns() {
    let repo = generated(&regen(COPY, "    advisory: true\n"));
    repo.write("gen/out.txt", "hand edit\n");
    repo.commit_all("edit");
    let report = run(&repo, Trigger::Ci, &["gen"]);
    assert_eq!(
        one(&report, "regenerated/differs").severity,
        Severity::Warning
    );
    assert_eq!(check(&report, "gen").status, CheckStatus::Warn);
}
