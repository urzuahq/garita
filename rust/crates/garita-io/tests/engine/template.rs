use std::fs;
use std::path::PathBuf;

use garita_core::config::Config;
use garita_core::report::{Report, Severity};
use garita_core::risk::{RiskPolicy, Touched};
use garita_io::doctor::{self, Request};
use garita_io::hooks;

use crate::support::{Repo, assert_contract};

fn template() -> String {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../../docs/reference/config-template.yaml");
    fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

fn policy() -> RiskPolicy {
    Config::parse(&template()).unwrap().risk.unwrap()
}

fn class_of(policy: &RiskPolicy, path: &str) -> String {
    let m = policy.match_change(&[Touched::path(path)]);
    policy.class(m.class).unwrap().name.clone()
}

#[test]
fn rfc_9_shows_the_template_as_it_is() {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(
        "../../../docs/rfc/RFC-9-protected-by-default-specs-locks-and-test-infrastructure.md",
    );
    let rfc = fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    let block = format!("\n```yaml\n{}```\n", template());
    assert!(rfc.contains(&block), "RFC-9 §1 differs from the template");
}

#[test]
fn the_template_parses_as_an_observed_policy_of_three_classes() {
    let policy = policy();
    let names: Vec<&str> = policy.classes.iter().map(|c| c.name.as_str()).collect();
    assert_eq!(names, ["routine", "standard", "guarded"]);
    assert_eq!(policy.default, Some(1));
    assert!(!policy.enforce);
}

#[test]
fn the_template_protects_specs_locks_and_test_infrastructure() {
    let policy = policy();
    for path in [
        "specs/gate.md",
        "model/Gate.tla",
        "model/Gate.TLA",
        "model/gate.qnt",
        "web/vitest.workspace.ts",
        "verification/harness.rs",
        "proofs/bound.rs",
        "crates/core/verification.lock",
        "acceptance.lock",
        ".gitattributes",
        "web/.gitattributes",
        "web/vitest.config.ts",
        "jest.config.js",
        "e2e/playwright.config.ts",
        "py/pytest.ini",
        "rust/.config/nextest.toml",
    ] {
        assert_eq!(class_of(&policy, path), "guarded", "{path}");
    }
}

#[test]
fn the_template_leaves_tests_snapshots_and_lockfiles_to_their_class() {
    let policy = policy();
    for path in [
        "spec/gate_spec.rb",
        "test/specs/a.spec.ts",
        "e2e/specs/checkout.spec.ts",
        "app/services/verification/email.rb",
        "src/proofs/merkle.ts",
        "src/gate.test.ts",
        "tests/__snapshots__/gate.snap",
        "tests/conftest.py",
        "Cargo.lock",
        "package-lock.json",
    ] {
        assert_eq!(class_of(&policy, path), "standard", "{path}");
    }
    assert_eq!(class_of(&policy, "docs/guide.md"), "routine");
}

fn doctor_of_template() -> Report {
    let repo = Repo::new();
    repo.tool("garita", "exit 0");
    repo.config(&template());
    assert_eq!(hooks::install(&repo.root(), false).exit_code(), 0);
    let v = doctor::doctor(&Request {
        dir: repo.root(),
        version: "0.1.0".to_string(),
        path: Some(repo.base().join("bin").into_os_string()),
        base: None,
    });
    assert_contract(&v.report);
    v.report
}

#[test]
fn doctor_finds_nothing_above_info_in_a_repository_using_the_template() {
    let report = doctor_of_template();
    assert_eq!(report.exit_code(), 0, "{report:#?}");
    assert!(
        report.findings.iter().all(|f| f.severity == Severity::Info),
        "{report:#?}"
    );
}
