use std::fs;
use std::path::PathBuf;

use garita_core::report::{ErrorKind, RunStatus, Trigger};

use crate::native::{calls, fake, native_config, report};
use crate::support::{Repo, finding, run_rules};

/// Declares `--actors` among the fake tool's gate command's args, as urzua 0.4.17 does.
fn takes_actors(repo: &Repo, name: &str) {
    let path = repo.base().join(format!("{name}.describe"));
    let text = fs::read_to_string(&path).unwrap();
    let scopes = r#""scopes":["paths","base-ref"],"#;
    let args = r#""args":[{"name":"--base","kind":"option"},{"name":"--actors","kind":"option","type":"path"}],"#;
    fs::write(&path, text.replace(scopes, &format!("{scopes}{args}"))).unwrap();
}

fn actors_file(repo: &Repo) -> PathBuf {
    let path = repo.base().join("actors.json");
    fs::write(&path, r#"{"schema":1,"pr_author":"a","approvers":[]}"#).unwrap();
    path
}

fn feature(repo: &Repo, extra: &str) -> String {
    let tool = fake(repo, "urzua", "1.0", 0, &report(false, "", 1));
    repo.config(&native_config(&tool, extra));
    repo.commit_all("base");
    repo.git(&["switch", "-q", "-c", "feature"]);
    repo.write("docs/a.md", "a\n");
    repo.commit_all("change");
    tool
}

#[test]
fn a_base_run_forwards_actors_joined_to_a_tool_that_takes_them() {
    let repo = Repo::new();
    feature(&repo, "");
    takes_actors(&repo, "urzua");
    let actors = actors_file(&repo);
    let mut request = repo.request(Trigger::Push);
    request.base = Some("main".into());
    request.actors = Some(actors.clone());
    let out = repo.run_request(&request);
    assert_eq!(out.exit_code(), 0, "{:#?}", out.report);
    let expected = format!("check --base main --actors={}", actors.display());
    assert_eq!(calls(&repo, "urzua"), ["describe", expected.as_str()]);
    assert!(!run_rules(&out.report).contains(&"actors-unused"));
}

#[test]
fn a_relative_actors_path_is_made_absolute_from_where_the_run_starts() {
    let repo = Repo::new();
    feature(&repo, "    cwd: docs\n");
    takes_actors(&repo, "urzua");
    let actors = actors_file(&repo);
    let mut request = repo.request(Trigger::Push);
    request.base = Some("main".into());
    request.actors = Some(PathBuf::from("../actors.json"));
    let out = repo.run_request(&request);
    assert_eq!(out.exit_code(), 0, "{:#?}", out.report);
    let expected = format!("check --base main --actors={}", actors.display());
    assert_eq!(calls(&repo, "urzua")[1], expected);
}

#[test]
fn a_paths_run_does_not_forward_actors_and_reports_them_unused() {
    let repo = Repo::new();
    let tool = fake(&repo, "urzua", "1.0", 0, &report(false, "", 1));
    takes_actors(&repo, "urzua");
    repo.config(&native_config(&tool, "    globs: [\"docs/**\"]\n"));
    repo.commit_all("base");
    repo.write("docs/a.md", "a\n");
    repo.stage(&["docs/a.md"]);
    let mut request = repo.request(Trigger::Commit);
    request.actors = Some(actors_file(&repo));
    let out = repo.run_request(&request);
    assert_eq!(out.exit_code(), 0, "{:#?}", out.report);
    assert_eq!(calls(&repo, "urzua"), ["describe", "check docs/a.md"]);
    assert!(run_rules(&out.report).contains(&"actors-unused"));
}

#[test]
fn a_tool_that_does_not_take_actors_runs_unchanged() {
    let repo = Repo::new();
    feature(&repo, "");
    let mut request = repo.request(Trigger::Push);
    request.base = Some("main".into());
    request.actors = Some(actors_file(&repo));
    let out = repo.run_request(&request);
    assert_eq!(out.exit_code(), 0, "{:#?}", out.report);
    assert_eq!(calls(&repo, "urzua"), ["describe", "check --base main"]);
    let unused = &finding(&out.report, "actors-unused").message;
    assert!(unused.contains("given to no check"), "{unused}");
}

#[test]
fn an_adapter_check_is_never_given_actors() {
    let repo = Repo::new();
    let log = repo.log_path("lint");
    let lint = repo.tool(
        "lint",
        &format!("printf '%s\\n' \"$*\" >> '{}'", log.display()),
    );
    repo.config(&format!(
        "schema_version: 1\nchecks:\n  lint:\n    run: {lint} --quiet\n"
    ));
    repo.commit_all("base");
    repo.git(&["switch", "-q", "-c", "feature"]);
    repo.write("docs/a.md", "a\n");
    repo.commit_all("change");
    let mut request = repo.request(Trigger::Push);
    request.base = Some("main".into());
    request.actors = Some(actors_file(&repo));
    let out = repo.run_request(&request);
    assert_eq!(out.exit_code(), 0, "{:#?}", out.report);
    assert_eq!(repo.log("lint"), ["--quiet"]);
    assert!(run_rules(&out.report).contains(&"actors-unused"));
}

#[test]
fn an_actors_file_inside_the_work_tree_is_a_usage_error() {
    let repo = Repo::new();
    feature(&repo, "");
    takes_actors(&repo, "urzua");
    repo.write("ci/actors.json", "{}");
    let mut request = repo.request(Trigger::Push);
    request.base = Some("main".into());
    request.actors = Some(repo.root().join("ci/actors.json"));
    let out = repo.run_request(&request);
    assert_eq!(out.report.status, RunStatus::NotRun);
    assert_eq!(
        out.report.error_kinds.as_deref(),
        Some(&[ErrorKind::Usage][..])
    );
    let error = out.report.error.as_deref().unwrap();
    assert!(
        error.contains("`ci/actors.json` lies inside the work tree"),
        "{error}"
    );
    assert!(calls(&repo, "urzua").is_empty());
}

#[test]
fn a_symlink_in_the_work_tree_to_an_actors_file_outside_is_refused() {
    let repo = Repo::new();
    feature(&repo, "");
    let outside = actors_file(&repo);
    std::os::unix::fs::symlink(&outside, repo.root().join("actors.json")).unwrap();
    let mut request = repo.request(Trigger::Push);
    request.base = Some("main".into());
    request.actors = Some(PathBuf::from("actors.json"));
    let out = repo.run_request(&request);
    assert_eq!(out.report.status, RunStatus::NotRun);
    assert_eq!(
        out.report.error_kinds.as_deref(),
        Some(&[ErrorKind::Usage][..])
    );
}

#[test]
fn a_missing_actors_file_is_a_usage_error() {
    let repo = Repo::new();
    feature(&repo, "");
    let mut request = repo.request(Trigger::Push);
    request.base = Some("main".into());
    request.actors = Some(repo.base().join("absent.json"));
    let out = repo.run_request(&request);
    assert_eq!(out.report.status, RunStatus::NotRun);
    assert_eq!(
        out.report.error_kinds.as_deref(),
        Some(&[ErrorKind::Usage][..])
    );
    assert!(
        out.report
            .error
            .as_deref()
            .unwrap()
            .contains("cannot be read"),
        "{:#?}",
        out.report
    );
    assert!(calls(&repo, "urzua").is_empty());
}

#[test]
fn a_directory_given_as_actors_is_a_usage_error() {
    let repo = Repo::new();
    feature(&repo, "");
    let mut request = repo.request(Trigger::Push);
    request.base = Some("main".into());
    request.actors = Some(repo.base().join("bin"));
    let out = repo.run_request(&request);
    assert_eq!(
        out.report.error_kinds.as_deref(),
        Some(&[ErrorKind::Usage][..])
    );
    assert!(
        out.report
            .error
            .as_deref()
            .unwrap()
            .contains("not a regular file")
    );
}

fn refused_as_usage(out: &garita_io::engine::Outcome) {
    assert_eq!(out.report.status, RunStatus::NotRun, "{:#?}", out.report);
    assert_eq!(
        out.report.error_kinds.as_deref(),
        Some(&[ErrorKind::Usage][..])
    );
    let error = out.report.error.as_deref().unwrap();
    assert!(error.contains("lies inside the work tree"), "{error}");
}

#[test]
fn an_actors_file_reached_through_a_symlinked_directory_in_the_work_tree_is_refused() {
    let repo = Repo::new();
    feature(&repo, "");
    takes_actors(&repo, "urzua");
    let outside = repo.base().join("outside");
    fs::create_dir(&outside).unwrap();
    fs::write(outside.join("a.json"), "{}").unwrap();
    std::os::unix::fs::symlink(&outside, repo.root().join("dir")).unwrap();
    let mut request = repo.request(Trigger::Push);
    request.base = Some("main".into());
    request.actors = Some(PathBuf::from("dir/a.json"));
    let out = repo.run_request(&request);
    refused_as_usage(&out);
    assert!(calls(&repo, "urzua").is_empty());
}

#[test]
fn a_symlink_chain_that_hops_through_the_work_tree_is_refused() {
    let repo = Repo::new();
    feature(&repo, "");
    takes_actors(&repo, "urzua");
    let actors = actors_file(&repo);
    let hop = repo.root().join("hop");
    std::os::unix::fs::symlink(&actors, &hop).unwrap();
    let first = repo.base().join("first");
    std::os::unix::fs::symlink(&hop, &first).unwrap();
    let mut request = repo.request(Trigger::Push);
    request.base = Some("main".into());
    request.actors = Some(first);
    let out = repo.run_request(&request);
    refused_as_usage(&out);
    assert!(calls(&repo, "urzua").is_empty());
}

#[test]
fn a_relative_actors_path_resolves_against_a_request_dir_below_the_root() {
    let repo = Repo::new();
    feature(&repo, "");
    takes_actors(&repo, "urzua");
    let actors = actors_file(&repo);
    let mut request = repo.request(Trigger::Push);
    request.dir = repo.root().join("docs");
    request.base = Some("main".into());
    request.actors = Some(PathBuf::from("../../actors.json"));
    let out = repo.run_request(&request);
    assert_eq!(out.exit_code(), 0, "{:#?}", out.report);
    let expected = format!("check --base main --actors={}", actors.display());
    assert_eq!(calls(&repo, "urzua"), ["describe", expected.as_str()]);
    assert!(!run_rules(&out.report).contains(&"actors-unused"));
}

#[test]
fn a_check_its_stage_skips_before_it_runs_leaves_actors_unused() {
    let repo = Repo::new();
    let tool = fake(&repo, "urzua", "1.0", 0, &report(false, "", 1));
    takes_actors(&repo, "urzua");
    let fail = repo.tool("fail", "echo broken; exit 1");
    repo.config(&format!(
        "schema_version: 1\nstages: [static, test]\nchecks:\n  lint:\n    run: {fail}\n    \
         stage: static\n  records:\n    native: {tool}\n    stage: test\n"
    ));
    repo.commit_all("base");
    repo.git(&["switch", "-q", "-c", "feature"]);
    repo.write("docs/a.md", "a\n");
    repo.commit_all("change");
    let mut request = repo.request(Trigger::Push);
    request.base = Some("main".into());
    request.actors = Some(actors_file(&repo));
    let out = repo.run_request(&request);
    assert_eq!(out.report.status, RunStatus::Fail, "{:#?}", out.report);
    assert!(out.report.error.is_none(), "{:#?}", out.report);
    assert!(!calls(&repo, "urzua").iter().any(|c| c.contains("--actors")));
    assert!(run_rules(&out.report).contains(&"actors-unused"));
}

#[test]
fn a_run_that_ends_in_an_error_reports_no_actors_unused() {
    let repo = Repo::new();
    feature(&repo, "");
    let mut request = repo.request(Trigger::Push);
    request.base = Some("main".into());
    request.actors = Some(actors_file(&repo));
    request.checks = vec!["records".into(), "absent".into()];
    let out = repo.run_request(&request);
    assert!(out.report.error.is_some(), "{:#?}", out.report);
    assert!(!run_rules(&out.report).contains(&"actors-unused"));
}

#[test]
fn a_run_without_a_base_ref_ignores_actors_unchecked_and_reports_them_unused() {
    let repo = Repo::new();
    let tool = fake(&repo, "urzua", "1.0", 0, &report(false, "", 1));
    takes_actors(&repo, "urzua");
    repo.config(&native_config(&tool, ""));
    repo.write("ci/actors.json", "{}");
    repo.commit_all("base");
    for actors in [
        repo.root().join("ci/actors.json"),
        repo.base().join("absent.json"),
    ] {
        let mut request = repo.request(Trigger::Push);
        request.actors = Some(actors);
        let out = repo.run_request(&request);
        assert_eq!(out.exit_code(), 0, "{:#?}", out.report);
        assert!(out.report.error.is_none(), "{:#?}", out.report);
        let unused = &finding(&out.report, "actors-unused").message;
        assert!(unused.contains("has no --base"), "{unused}");
    }
    assert!(!calls(&repo, "urzua").iter().any(|c| c.contains("--actors")));
}

#[test]
fn a_relative_link_target_climbing_into_the_work_tree_is_refused() {
    let repo = Repo::new();
    feature(&repo, "");
    takes_actors(&repo, "urzua");
    repo.write("ci/actors.json", "{}");
    let outside = repo.base().join("outside");
    fs::create_dir(&outside).unwrap();
    let link = outside.join("link");
    std::os::unix::fs::symlink("../repo/ci/actors.json", &link).unwrap();
    let mut request = repo.request(Trigger::Push);
    request.base = Some("main".into());
    request.actors = Some(link);
    let out = repo.run_request(&request);
    refused_as_usage(&out);
    assert!(calls(&repo, "urzua").is_empty());
}

#[test]
fn a_symlink_loop_is_a_usage_error() {
    let repo = Repo::new();
    feature(&repo, "");
    takes_actors(&repo, "urzua");
    let a = repo.base().join("a");
    let b = repo.base().join("b");
    std::os::unix::fs::symlink(&b, &a).unwrap();
    std::os::unix::fs::symlink(&a, &b).unwrap();
    let mut request = repo.request(Trigger::Push);
    request.base = Some("main".into());
    request.actors = Some(a);
    let out = repo.run_request(&request);
    assert_eq!(out.report.status, RunStatus::NotRun, "{:#?}", out.report);
    assert_eq!(
        out.report.error_kinds.as_deref(),
        Some(&[ErrorKind::Usage][..])
    );
    assert!(calls(&repo, "urzua").is_empty());
}

#[cfg(target_os = "macos")]
#[test]
fn an_actors_file_in_the_work_tree_spelled_in_another_case_is_refused() {
    let repo = Repo::new();
    feature(&repo, "");
    takes_actors(&repo, "urzua");
    repo.write("ci/actors.json", "{}");
    let mut request = repo.request(Trigger::Push);
    request.base = Some("main".into());
    request.actors = Some(repo.base().join("REPO/ci/actors.json"));
    let out = repo.run_request(&request);
    refused_as_usage(&out);
    assert!(calls(&repo, "urzua").is_empty());
}

#[test]
fn a_hard_linked_actors_file_is_refused() {
    let repo = Repo::new();
    feature(&repo, "");
    takes_actors(&repo, "urzua");
    let actors = actors_file(&repo);
    fs::hard_link(&actors, repo.base().join("linked.json")).unwrap();
    let mut request = repo.request(Trigger::Push);
    request.base = Some("main".into());
    request.actors = Some(actors);
    let out = repo.run_request(&request);
    assert_eq!(out.report.status, RunStatus::NotRun, "{:#?}", out.report);
    let error = out.report.error.as_deref().unwrap();
    assert!(error.contains("other hard links"), "{error}");
    assert!(calls(&repo, "urzua").is_empty());
}
