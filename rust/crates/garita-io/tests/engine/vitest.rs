use garita_core::report::{CheckKind, CheckStatus, Severity};

use crate::support::{Repo, check, finding, rules};

const FAILING: &str = r#"{"numTotalTests":2,"success":false,"testResults":[{"name":"'"$PWD"'/src/math.test.ts","status":"failed","message":"","assertionResults":[{"fullName":"math adds","status":"passed","failureMessages":[]},{"fullName":"math subtracts","status":"failed","failureMessages":["AssertionError: expected 2 to be 1\n    at '"$PWD"'/src/math.test.ts:9:19"]}]}]}"#;
const PASSING: &str = r#"{"numTotalTests":1,"success":true,"testResults":[{"name":"'"$PWD"'/src/ok.test.ts","status":"passed","message":"","assertionResults":[{"fullName":"passes","status":"passed","failureMessages":[]}]}]}"#;
const EMPTY: &str = r#"{"numTotalTests":0,"success":true,"testResults":[]}"#;

/// A fake `vitest` that logs `<cwd>|<args>`, prints its report on stdout in `packages/app` as
/// Vitest 4 does, and writes it to a file it names in `packages/lib` as Vitest 5 does.
fn partition_repo(lib_report: &str) -> Repo {
    let repo = Repo::new();
    let log = repo.log_path("test");
    let tool = repo.tool(
        "vitest",
        &format!(
            "printf '%s|%s\\n' \"$PWD\" \"$*\" >> '{log}'\n\
             case \"$PWD\" in\n\
             */packages/app) printf '%s\\n' '{FAILING}'; exit 1;;\n\
             *) mkdir -p .vitest/json; printf '%s\\n' '{lib_report}' > .vitest/json/output.json\n\
             echo \"JSON report written to $PWD/.vitest/json/output.json\";;\n\
             esac",
            log = log.display(),
        ),
    );
    repo.config(&format!(
        "schema_version: 1\nchecks:\n  test:\n    run: {tool} run {{files}}\n    parser: vitest\n    \
         partition: {{ by: dir, roots: ['packages/*'] }}\n"
    ));
    let files = [
        "packages/app/src/math.test.ts",
        "packages/lib/src/ok.test.ts",
    ];
    for f in files {
        repo.write(f, "x\n");
    }
    repo.stage(&files);
    repo
}

#[test]
fn vitest_runs_per_package_and_maps_failed_tests_back_to_the_repository() {
    let repo = partition_repo(PASSING);
    let out = repo.run();
    let root = repo.root();
    let mut log = repo.log("test");
    log.sort();
    assert_eq!(
        log,
        [
            format!(
                "{}/packages/app|run src/math.test.ts --reporter=json",
                root.display()
            ),
            format!(
                "{}/packages/lib|run src/ok.test.ts --reporter=json",
                root.display()
            ),
        ]
    );
    let entry = check(&out.report, "test");
    assert_eq!(entry.status, CheckStatus::Fail);
    assert_eq!(entry.kind, CheckKind::Test);
    assert_eq!(entry.examined.get("files"), Some(&2));
    assert_eq!(rules(&out.report, "test"), ["vitest/test-failed"]);
    let f = finding(&out.report, "vitest/test-failed");
    assert_eq!(f.severity, Severity::Error);
    assert_eq!(f.file.as_deref(), Some("packages/app/src/math.test.ts"));
    assert_eq!(f.line.map(|l| l.get()), Some(9));
    assert_eq!(
        f.message,
        "math subtracts: AssertionError: expected 2 to be 1"
    );
}

#[test]
fn vitest_with_no_tests_in_a_package_is_not_a_quiet_pass() {
    let repo = partition_repo(EMPTY);
    let out = repo.run();
    let empty = finding(&out.report, "empty-unit");
    assert_eq!(empty.severity, Severity::Warning);
    assert!(empty.message.contains("packages/lib"), "{}", empty.message);
}

#[test]
fn vitest_report_that_cannot_be_read_is_not_a_pass() {
    let repo = Repo::new();
    let tool = repo.tool(
        "vitest",
        "echo \"JSON report written to $PWD/missing.json\"",
    );
    repo.config(&format!(
        "schema_version: 1\nchecks:\n  test:\n    run: {tool} run\n    parser: vitest\n"
    ));
    repo.write("a.test.ts", "x\n");
    repo.stage(&["a.test.ts"]);
    let out = repo.run();
    let crash = finding(&out.report, "crash");
    assert!(crash.message.contains("did not read"), "{}", crash.message);
    let entry = check(&out.report, "test");
    assert!(
        entry
            .output_notable
            .iter()
            .any(|l| l.starts_with("cannot read the report missing.json")),
        "{:?}",
        entry.output_notable
    );
}
