use std::path::Path;
use std::time::{Duration, SystemTime};

use garita_core::report::{CheckKind, CheckStatus, Severity};

use crate::support::{Repo, check, finding, rules};

const FAILING: &str = r#"{"numTotalTests":2,"success":false,"testResults":[{"name":"'"$PWD"'/src/math.test.ts","status":"failed","message":"","assertionResults":[{"fullName":"math adds","status":"passed","failureMessages":[]},{"fullName":"math subtracts","status":"failed","failureMessages":["AssertionError: expected 2 to be 1\n    at '"$PWD"'/src/math.test.ts:9:19"]}]}]}"#;
const PASSING: &str = r#"{"numTotalTests":1,"success":true,"testResults":[{"name":"'"$PWD"'/src/ok.test.ts","status":"passed","message":"","assertionResults":[{"fullName":"passes","status":"passed","failureMessages":[]}]}]}"#;
const EMPTY: &str = r#"{"numTotalTests":0,"success":true,"testResults":[]}"#;

/// A fake `vitest` that logs `<cwd>|<args>`, sets `$out` to the file its argv names for the
/// JSON report, then runs `body`.
fn vitest_repo(body: &str, args: &str, partition: bool) -> Repo {
    let repo = Repo::new();
    let log = repo.log_path("test");
    let tool = repo.tool(
        "vitest",
        &format!(
            "printf '%s|%s\\n' \"$PWD\" \"$*\" >> '{log}'\n\
             out=\n\
             for a in \"$@\"; do case \"$a\" in\n\
             --outputFile.json=*) out=${{a#--outputFile.json=}};;\n\
             --outputFile=*) out=${{a#--outputFile=}};;\n\
             esac; done\n{body}",
            log = log.display(),
        ),
    );
    let partition = if partition {
        "\n    partition: { by: dir, roots: ['packages/*'] }"
    } else {
        ""
    };
    repo.config(&format!(
        "schema_version: 1\nchecks:\n  test:\n    run: {tool} run {args}\n    parser: vitest{partition}\n"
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

/// `packages/app` fails a test and `packages/lib` writes `lib_report`, each to its `$out`.
fn partition_repo(lib_report: &str, args: &str) -> Repo {
    vitest_repo(
        &format!(
            "case \"$PWD\" in\n\
             */packages/app) printf '%s\\n' '{FAILING}' > \"$out\"; exit 1;;\n\
             *) printf '%s\\n' '{lib_report}' > \"$out\";;\n\
             esac"
        ),
        args,
        true,
    )
}

fn crash_message(repo: &Repo) -> String {
    let out = repo.run();
    let entry = check(&out.report, "test");
    assert_ne!(
        entry.status,
        CheckStatus::Pass,
        "{:#?}",
        out.report.findings
    );
    finding(&out.report, "crash").message.clone()
}

#[test]
fn vitest_runs_per_package_and_maps_failed_tests_back_to_the_repository() {
    let repo = partition_repo(PASSING, "{files}");
    let out = repo.run();
    let root = repo.root();
    let mut log = repo.log("test");
    log.sort();
    let mut reports = Vec::new();
    for (line, (pkg, file)) in log
        .iter()
        .zip([("app", "math.test.ts"), ("lib", "ok.test.ts")])
    {
        let prefix = format!(
            "{}/packages/{pkg}|run src/{file} --reporter=json --outputFile.json=",
            root.display()
        );
        let report = line
            .strip_prefix(&prefix)
            .unwrap_or_else(|| panic!("{line}"));
        assert!(Path::new(report).is_absolute(), "{report}");
        assert!(!Path::new(report).starts_with(&root), "{report}");
        assert!(!Path::new(report).exists(), "{report} is removed");
        reports.push(report.to_string());
    }
    assert_eq!(reports.len(), 2);
    assert_ne!(reports[0], reports[1], "each unit has its own report");
    let command = repo.receipt_of(&out.report).checks[0].command.clone();
    assert!(command.contains("--reporter=json"), "{command}");
    assert!(
        !command.contains("--outputFile"),
        "garita's own report path is not recorded: {command}"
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
    let repo = partition_repo(EMPTY, "{files}");
    let out = repo.run();
    let empty = finding(&out.report, "empty-unit");
    assert_eq!(empty.severity, Severity::Warning);
    assert!(empty.message.contains("packages/lib"), "{}", empty.message);
}

#[test]
fn units_naming_the_same_report_file_each_read_their_own() {
    let repo = partition_repo(PASSING, "--outputFile=../../shared.json");
    let out = repo.run();
    for line in repo.log("test") {
        assert!(
            line.ends_with("|run --outputFile=../../shared.json --reporter=json"),
            "{line}"
        );
    }
    assert_eq!(check(&out.report, "test").status, CheckStatus::Fail);
    assert_eq!(rules(&out.report, "test"), ["vitest/test-failed"]);
    assert_eq!(check(&out.report, "test").examined.get("files"), Some(&2));
}

#[test]
fn what_a_test_prints_on_stdout_is_never_the_report() {
    let body = format!(
        "printf '%s\\n' '{PASSING}' > fake.json\n\
         echo \"JSON report written to $PWD/fake.json\"\n\
         printf '%s\\n' '{PASSING}'\n\
         exit \"${{FAKE_EXIT:-0}}\""
    );
    let repo = vitest_repo(&body, "", false);
    let message = crash_message(&repo);
    assert!(message.contains("wrote no JSON report to /"), "{message}");
    let failing = vitest_repo(&body.replace("${FAKE_EXIT:-0}", "1"), "", false);
    let out = failing.run();
    assert_eq!(check(&out.report, "test").status, CheckStatus::Fail);
    assert_eq!(rules(&out.report, "test"), ["vitest/unrecognized-output"]);
}

#[test]
fn a_report_that_is_not_a_regular_file_is_not_read() {
    let passing = format!("printf '%s\\n' '{PASSING}' > real.json\n");
    for (make, said) in [
        ("mkdir report.json", "is not a regular file"),
        ("mkfifo report.json", "is not a regular file"),
        (
            &*format!("{passing}ln -s real.json report.json"),
            "is a symbolic link",
        ),
    ] {
        let repo = vitest_repo(make, "--outputFile.json=report.json", false);
        let message = crash_message(&repo);
        assert!(message.contains("report.json"), "{make}: {message}");
        assert!(message.contains(said), "{make}: {message}");
    }
}

#[test]
fn a_unit_that_writes_nothing_to_a_shared_report_file_did_not_pass() {
    let repo = vitest_repo(
        &format!(
            "case \"$PWD\" in\n\
             */packages/app) printf '%s\\n' '{PASSING}' > \"$out\";;\n\
             esac"
        ),
        "--outputFile=../../shared.json",
        true,
    );
    let message = crash_message(&repo);
    assert!(message.contains("wrote no JSON report"), "{message}");
    assert!(message.contains("shared.json"), "{message}");
}

#[test]
fn a_report_left_from_before_the_run_is_not_read() {
    let hour = Duration::from_secs(3600);
    for mtime in [SystemTime::now() - hour, SystemTime::now() + hour] {
        let repo = vitest_repo("exit 0", "--outputFile=report.json", false);
        repo.write(
            "report.json",
            &PASSING.replace(r#"'"$PWD"'"#, &repo.root().display().to_string()),
        );
        let file = std::fs::File::options()
            .write(true)
            .open(repo.root().join("report.json"))
            .unwrap();
        file.set_modified(mtime).unwrap();
        let message = crash_message(&repo);
        assert!(
            message.contains("unchanged since before"),
            "{mtime:?}: {message}"
        );
    }
}

#[test]
fn a_report_that_does_not_parse_keeps_what_vitest_printed() {
    let repo = vitest_repo(
        "printf '{\"testResults\": [' > \"$out\"\necho 'Error: the config failed to load'",
        "",
        false,
    );
    let out = repo.run();
    let message = &finding(&out.report, "crash").message;
    assert!(message.contains("did not parse"), "{message}");
    assert!(!message.contains("--reporter"), "{message}");
    let notable = &check(&out.report, "test").output_notable;
    assert!(
        notable.iter().any(|l| l.contains("config failed to load")),
        "{notable:?}"
    );
}

/// `app` prints a failing report as Vitest 4 does, `lib` is replayed from turbo's cache with a
/// log naming a failing report file, and `docs` runs another tool.
#[test]
fn vitest_through_turbo_reads_each_tasks_log_and_never_a_report_file() {
    let repo = Repo::new();
    let root = repo.root();
    let failing = FAILING.replace(r#"'"$PWD"'"#, &format!("{}/packages/app", root.display()));
    let stale = FAILING.replace(r#"'"$PWD"'"#, &format!("{}/packages/lib", root.display()));
    repo.write("packages/lib/report.json", &stale);
    let task = |pkg: &str, hit: &str, code: i32| {
        format!(
            "{{\"taskId\":\"{pkg}#test\",\"task\":\"test\",\"package\":\"{pkg}\",\
             \"directory\":\"packages/{pkg}\",\"logFile\":\"packages/{pkg}/.turbo/turbo-test.log\",\
             \"cache\":{{\"status\":\"{hit}\"}},\"execution\":{{\"exitCode\":{code}}}}}"
        )
    };
    let summary = format!(
        "{{\"tasks\":[{},{},{}]}}",
        task("app", "MISS", 1),
        task("lib", "HIT", 0),
        task("docs", "MISS", 0)
    );
    let log = repo.log_path("turbo");
    let tool = repo.tool(
        "turbo",
        &format!(
            "printf '%s\\n' \"$*\" >> '{log}'\n\
             mkdir -p .turbo/runs packages/app/.turbo packages/lib/.turbo packages/docs/.turbo\n\
             printf '%s\\n' '{failing}' > packages/app/.turbo/turbo-test.log\n\
             printf 'JSON report written to {root}/packages/lib/report.json\\n' \
             > packages/lib/.turbo/turbo-test.log\n\
             printf 'markdownlint: checked 3 files\\n' > packages/docs/.turbo/turbo-test.log\n\
             printf '%s' '{summary}' > .turbo/runs/V.json\n\
             exit 1",
            log = log.display(),
            root = root.display(),
        ),
    );
    repo.config(&format!(
        "schema_version: 1\nchecks:\n  test:\n    run: {tool} run test\n    parser: vitest\n    \
         via: turbo\n"
    ));
    repo.write("packages/app/src/math.test.ts", "x\n");
    repo.stage(&["packages/app/src/math.test.ts"]);
    let out = repo.run();
    assert_eq!(repo.log("turbo"), ["run test --summarize --continue"]);
    let errors: Vec<_> = out
        .report
        .findings
        .iter()
        .filter(|f| f.severity == Severity::Error)
        .collect();
    assert_eq!(errors.len(), 1, "{:#?}", out.report.findings);
    assert_eq!(errors[0].rule, "vitest/test-failed");
    assert_eq!(
        errors[0].file.as_deref(),
        Some("packages/app/src/math.test.ts")
    );
    assert_eq!(check(&out.report, "test").status, CheckStatus::Fail);
}
