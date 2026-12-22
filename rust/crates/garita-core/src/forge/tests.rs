use std::cell::RefCell;
use std::collections::BTreeMap;

use serde_json::{Value, json};

use super::codeowners::Codeowners;
use super::*;
use crate::config::Config;

const HEALTHY: &str = include_str!("../../tests/fixtures/forge/healthy.json");
const RULES_PATH: &str = "/repos/acme/widgets/rules/branches/main?per_page=100&page=1";
const LIST_PATH: &str = "/repos/acme/widgets/rulesets?includes_parents=true&per_page=100&page=1";
const CODEOWNERS_PATH: &str = "/repos/acme/widgets/contents/.github/CODEOWNERS?ref=main";
const REVIEWS: &str = "/repos/acme/widgets/rulesets/1";
const NEEDS: &str = "/orgs/acme/rulesets/2";

/// GitHub's answers, recorded; a path nobody recorded fails as the network would.
#[derive(Default)]
struct Recorded {
    get: BTreeMap<String, (u16, Value)>,
    raw: BTreeMap<String, (u16, String)>,
    asked: RefCell<Vec<String>>,
}

impl Forge for Recorded {
    fn get(&self, path: &str) -> Reply {
        self.asked.borrow_mut().push(path.to_string());
        match self.get.get(path) {
            Some((status, body)) => Reply::Answered {
                status: *status,
                body: body.to_string(),
            },
            None => Reply::Failed(format!("nothing recorded for {path}")),
        }
    }

    fn get_raw(&self, path: &str) -> Reply {
        self.asked.borrow_mut().push(path.to_string());
        match self.raw.get(path) {
            Some((status, body)) => Reply::Answered {
                status: *status,
                body: body.clone(),
            },
            None => Reply::Answered {
                status: 404,
                body: String::new(),
            },
        }
    }
}

impl Recorded {
    fn healthy() -> Self {
        let v: Value = serde_json::from_str(HEALTHY).unwrap();
        let mut out = Self::default();
        for (path, r) in v["get"].as_object().unwrap() {
            let status = u16::try_from(r["status"].as_u64().unwrap()).unwrap();
            out.get.insert(path.clone(), (status, r["body"].clone()));
        }
        for (path, r) in v["raw"].as_object().unwrap() {
            let status = u16::try_from(r["status"].as_u64().unwrap()).unwrap();
            let body = r["body"].as_str().unwrap().to_string();
            out.raw.insert(path.clone(), (status, body));
        }
        out
    }

    fn edit(&mut self, path: &str, f: impl FnOnce(&mut Value)) -> &mut Self {
        f(&mut self.get.get_mut(path).unwrap().1);
        self
    }

    fn set(&mut self, path: &str, status: u16, body: Value) -> &mut Self {
        self.get.insert(path.to_string(), (status, body));
        self
    }

    fn codeowners(&mut self, text: &str) -> &mut Self {
        self.raw
            .insert(CODEOWNERS_PATH.to_string(), (200, text.to_string()));
        self
    }

    /// Drops the rule of `kind` from the branch's rules and from its ruleset.
    fn drop_rule(&mut self, kind: &str, ruleset: &str) -> &mut Self {
        let keep = |v: &mut Value| {
            v.as_array_mut()
                .unwrap()
                .retain(|r| r["type"].as_str() != Some(kind));
        };
        self.edit(RULES_PATH, keep);
        self.edit(ruleset, |r| keep(&mut r["rules"]))
    }

    /// Sets a parameter of the pull_request rule wherever it is recorded.
    fn pr(&mut self, key: &str, value: Value) -> &mut Self {
        let set = |rules: &mut Value| {
            for r in rules.as_array_mut().unwrap() {
                if r["type"] == "pull_request" {
                    r["parameters"][key] = value.clone();
                }
            }
        };
        self.edit(RULES_PATH, set);
        self.edit(REVIEWS, |r| set(&mut r["rules"]))
    }

    fn bypass(&mut self, ruleset: &str, actors: Value) -> &mut Self {
        self.edit(ruleset, |r| r["bypass_actors"] = actors)
    }

    /// Records every `main` answer again for `branch`.
    fn alias(&mut self, branch: &str) -> &mut Self {
        let swap = |p: &str| {
            p.replace("/branches/main", &format!("/branches/{branch}"))
                .replace("ref=main", &format!("ref={branch}"))
        };
        let get: Vec<_> = self.get.iter().map(|(p, v)| (swap(p), v.clone())).collect();
        self.get.extend(get);
        let raw: Vec<_> = self.raw.iter().map(|(p, v)| (swap(p), v.clone())).collect();
        self.raw.extend(raw);
        self
    }
}

const POLICY: &str = r#"
schema_version: 1
risk:
  classes:
    - { name: routine, approvals: 0 }
    - { name: guarded, approvals: 1 }
  default: routine
  protected: [".github/CODEOWNERS", "CODEOWNERS", "docs/CODEOWNERS"]
  match:
    - { paths: ["docs/**"], class: routine }
    - { paths: ["src/auth/**"], class: guarded }
  people:
    - { actor_type: OrganizationAdmin }
"#;

fn policy(yaml: &str) -> RiskPolicy {
    Config::parse(yaml).unwrap().risk.unwrap()
}

fn main() -> Target {
    Target {
        owner: "acme".into(),
        repo: "widgets".into(),
        branch: Some("main".into()),
    }
}

fn doctor(yaml: &str) -> DoctorConfig {
    Config::parse(yaml).unwrap().doctor
}

/// The findings, less the `doctor/status-unpinned` warning that who posts the status is not fully
/// verified.
fn run_with(forge: &Recorded, yaml: &str) -> Vec<Finding> {
    without_open_question(judge(forge, &main(), &policy(yaml), &doctor(yaml)))
}

fn without_open_question(mut found: Vec<Finding>) -> Vec<Finding> {
    found.retain(|f| {
        !(f.rule == "doctor/status-unpinned" && f.message.contains("not fully verified"))
    });
    found
}

fn run(forge: &Recorded) -> Vec<Finding> {
    run_with(forge, POLICY)
}

fn rules(found: &[Finding]) -> Vec<&str> {
    found.iter().map(|f| f.rule.as_str()).collect()
}

fn only<'a>(found: &'a [Finding], rule: &str) -> Vec<&'a Finding> {
    found.iter().filter(|f| f.rule == rule).collect()
}

fn one<'a>(found: &'a [Finding], rule: &str) -> &'a Finding {
    let hits = only(found, rule);
    assert_eq!(hits.len(), 1, "{rule} in {:#?}", rules(found));
    hits[0]
}

#[test]
fn a_forge_that_enforces_the_policy_has_no_finding() {
    let found = run(&Recorded::healthy());
    assert!(found.is_empty(), "{found:#?}");
}

#[test]
fn a_policy_where_no_class_needs_a_person_reads_nothing() {
    let forge = Recorded::default();
    let found = run_with(
        &forge,
        "schema_version: 1\nrisk:\n  classes: [{ name: only, approvals: 0 }]\n",
    );
    assert!(found.is_empty());
    assert!(forge.asked.borrow().is_empty());
}

#[test]
fn every_rule_raised_is_listed_as_extended_contract() {
    for rule in RULES {
        assert!(rule.starts_with("doctor/"));
    }
    let mut sorted = RULES.to_vec();
    sorted.sort_unstable();
    sorted.dedup();
    assert_eq!(sorted.len(), RULES.len());
}

#[test]
fn a_base_other_than_the_default_branch_is_a_warning_and_both_are_judged() {
    let mut forge = Recorded::healthy();
    forge.alias("release");
    forge.drop_rule("deletion", REVIEWS);
    let target = Target {
        branch: Some("release".into()),
        ..main()
    };
    let found = judge(&forge, &target, &policy(POLICY), &doctor(POLICY));
    let f = one(&found, "doctor/base-not-default");
    assert_eq!(f.severity, Severity::Warning);
    assert!(f.message.contains("`release`") && f.message.contains("`main`"));
    let rewritable = only(&found, "doctor/branch-rewritable");
    assert_eq!(rewritable.len(), 2, "{found:#?}");
    assert!(rewritable[0].message.starts_with("on `release`: "));
    assert!(rewritable[1].message.starts_with("on `main`: "));
}

#[test]
fn a_ruleset_without_bypass_actors_is_unreadable_and_the_other_checks_still_report() {
    let mut forge = Recorded::healthy();
    forge.edit(REVIEWS, |r| {
        r.as_object_mut().unwrap().remove("bypass_actors");
    });
    forge.set(
        "/repos/acme/widgets/actions/permissions/workflow",
        200,
        json!({ "can_approve_pull_request_reviews": true }),
    );
    let found = run(&forge);
    let f = one(&found, "doctor/rulesets-unreadable");
    assert_eq!(f.severity, Severity::Error);
    assert!(f.message.contains("bypass_actors"), "{}", f.message);
    assert!(found.iter().any(|f| f.rule == "doctor/actions-can-approve"));
    for passed_by_default in [
        "doctor/review-pr-not-required",
        "doctor/branch-rewritable",
        "doctor/needs-person-not-required",
    ] {
        assert!(!rules(&found).contains(&passed_by_default), "{found:#?}");
    }
}

#[test]
fn an_unreadable_source_is_an_error_even_when_the_policy_only_observes() {
    let mut forge = Recorded::healthy();
    forge.set(
        RULES_PATH,
        403,
        json!({ "message": "Resource not accessible" }),
    );
    let found = run_with(
        &forge,
        &POLICY.replace("risk:\n", "risk:\n  enforce: false\n"),
    );
    let f = one(&found, "doctor/rulesets-unreadable");
    assert_eq!(f.severity, Severity::Error);
    assert!(f.message.contains("HTTP 403"));
    assert!(!rules(&found).contains(&"doctor/review-pr-not-required"));
}

#[test]
fn a_ruleset_source_type_other_than_repository_or_organization_is_unreadable() {
    let mut forge = Recorded::healthy();
    forge.edit(RULES_PATH, |rules| {
        rules[3]["ruleset_source_type"] = json!("Enterprise");
    });
    let f = one(&run(&forge), "doctor/rulesets-unreadable").clone();
    assert!(f.message.contains("Enterprise"), "{}", f.message);
}

#[test]
fn a_protection_404_the_protected_field_does_not_explain_is_unreadable() {
    let mut forge = Recorded::healthy();
    forge.set(RULES_PATH, 200, json!([]));
    let found = run(&forge);
    let f = one(&found, "doctor/rulesets-unreadable");
    assert!(f.message.contains("/protection"), "{}", f.message);
    assert!(!rules(&found).contains(&"doctor/review-pr-not-required"));
}

#[test]
fn a_failed_read_of_the_repository_is_unreadable_and_names_it() {
    let forge = Recorded::default();
    let found = run(&forge);
    assert_eq!(rules(&found), ["doctor/rulesets-unreadable"]);
    assert!(found[0].message.contains("/repos/acme/widgets"));
}

#[test]
fn a_rule_found_only_in_an_evaluate_or_disabled_ruleset_is_not_active() {
    let mut forge = Recorded::healthy();
    forge.edit(LIST_PATH, |list| {
        let list = list.as_array_mut().unwrap();
        list.push(json!({ "id": 3, "name": "trial", "source_type": "Repository", "source": "acme/widgets", "enforcement": "evaluate" }));
        list.push(json!({ "id": 4, "name": "elsewhere", "source_type": "Repository", "source": "acme/widgets", "enforcement": "disabled" }));
        list.push(json!({ "id": 5, "name": "old", "source_type": "Repository", "source": "acme/widgets", "enforcement": "disabled" }));
    });
    let ruleset = |id: u64, enforcement: &str, include: &str, rule: &str| {
        json!({ "id": id, "name": "x", "enforcement": enforcement, "bypass_actors": [],
                "conditions": { "ref_name": { "include": [include], "exclude": [] } },
                "rules": [ { "type": rule } ] })
    };
    forge.set(
        "/repos/acme/widgets/rulesets/3",
        200,
        ruleset(3, "evaluate", "~DEFAULT_BRANCH", "required_signatures"),
    );
    forge.set(
        "/repos/acme/widgets/rulesets/4",
        200,
        ruleset(
            4,
            "disabled",
            "refs/heads/release/*",
            "required_linear_history",
        ),
    );
    forge.set(
        "/repos/acme/widgets/rulesets/5",
        200,
        ruleset(5, "disabled", "refs/heads/main", "deletion"),
    );
    let found = run(&forge);
    let f = one(&found, "doctor/ruleset-not-active");
    assert!(f.message.contains("required_signatures") && f.message.contains("`evaluate`"));
}

#[test]
fn no_pull_request_rule_misses_every_review_requirement() {
    let mut forge = Recorded::healthy();
    forge.drop_rule("pull_request", REVIEWS);
    let found = run(&forge);
    for rule in [
        "doctor/review-pr-not-required",
        "doctor/review-codeowners-not-required",
        "doctor/review-stale-kept",
        "doctor/review-last-push-not-required",
    ] {
        assert_eq!(one(&found, rule).severity, Severity::Error);
    }
}

#[test]
fn code_owner_review_off_is_codeowners_not_required() {
    let mut forge = Recorded::healthy();
    forge.pr("require_code_owner_review", json!(false));
    assert_eq!(
        rules(&run(&forge)),
        ["doctor/review-codeowners-not-required"]
    );
}

#[test]
fn branch_protection_asking_code_owners_counts_only_with_a_review_count() {
    let mut forge = Recorded::healthy();
    forge.pr("require_code_owner_review", json!(false));
    let protection = |count: u64| {
        json!({ "required_pull_request_reviews": { "require_code_owner_reviews": true, "required_approving_review_count": count,
                 "dismiss_stale_reviews": true, "require_last_push_approval": true },
                "enforce_admins": { "enabled": true }, "allow_force_pushes": { "enabled": false }, "allow_deletions": { "enabled": false } })
    };
    forge.set(
        "/repos/acme/widgets/branches/main/protection",
        200,
        protection(0),
    );
    assert_eq!(
        rules(&run(&forge)),
        ["doctor/review-codeowners-not-required"]
    );
    forge.set(
        "/repos/acme/widgets/branches/main/protection",
        200,
        protection(1),
    );
    assert!(run(&forge).is_empty());
}

#[test]
fn stale_reviews_kept_is_review_stale_kept() {
    let mut forge = Recorded::healthy();
    forge.pr("dismiss_stale_reviews_on_push", json!(false));
    assert_eq!(rules(&run(&forge)), ["doctor/review-stale-kept"]);
}

#[test]
fn last_push_approval_off_is_review_last_push_not_required() {
    let mut forge = Recorded::healthy();
    forge.pr("require_last_push_approval", json!(false));
    assert_eq!(
        rules(&run(&forge)),
        ["doctor/review-last-push-not-required"]
    );
}

#[test]
fn a_class_asking_for_two_approvals_is_review_count_low_as_a_warning() {
    let yaml = POLICY.replace(
        "{ name: guarded, approvals: 1 }",
        "{ name: guarded, approvals: 2 }",
    );
    let found = run_with(&Recorded::healthy(), &yaml);
    let f = one(&found, "doctor/review-count-low");
    assert_eq!(f.severity, Severity::Warning);
    assert!(f.message.contains("`guarded` (2)"));
    assert_eq!(found.len(), 1);
}

#[test]
fn an_admin_bypass_of_a_review_rule_is_info_and_any_other_is_a_warning() {
    let mut forge = Recorded::healthy();
    forge.bypass(
        REVIEWS,
        json!([
            { "actor_id": 1, "actor_type": "OrganizationAdmin", "bypass_mode": "always" },
            { "actor_id": 5, "actor_type": "RepositoryRole", "bypass_mode": "always" },
            { "actor_id": 77, "actor_type": "Integration", "bypass_mode": "always" }
        ]),
    );
    let found = run(&forge);
    let severities: Vec<Severity> = only(&found, "doctor/review-bypassable")
        .iter()
        .map(|f| f.severity)
        .collect();
    assert_eq!(
        severities,
        [Severity::Info, Severity::Info, Severity::Warning]
    );
    assert!(found[2].message.contains("Integration 77"));
}

#[test]
fn branch_protection_bypass_allowances_are_a_warning() {
    let mut forge = Recorded::healthy();
    forge.set(
        "/repos/acme/widgets/branches/main/protection",
        200,
        json!({ "required_pull_request_reviews": { "bypass_pull_request_allowances": { "users": [ { "login": "robot" } ], "teams": [], "apps": [] } },
                "enforce_admins": { "enabled": true }, "allow_force_pushes": { "enabled": false }, "allow_deletions": { "enabled": false } }),
    );
    let f = one(&run(&forge), "doctor/review-bypassable").clone();
    assert_eq!(f.severity, Severity::Warning);
    assert!(f.message.contains("users: robot"));
}

#[test]
fn deletion_or_force_push_left_open_is_branch_rewritable_at_the_policys_level() {
    let mut forge = Recorded::healthy();
    forge.drop_rule("non_fast_forward", REVIEWS);
    let f = one(&run(&forge), "doctor/branch-rewritable").clone();
    assert_eq!(f.severity, Severity::Error);
    assert!(f.message.contains("force pushes"));
    let observed = POLICY.replace("risk:\n", "risk:\n  enforce: false\n");
    let f = one(&run_with(&forge, &observed), "doctor/branch-rewritable").clone();
    assert_eq!(f.severity, Severity::Warning);
}

#[test]
fn no_rule_requiring_needs_person_is_needs_person_not_required() {
    let mut forge = Recorded::healthy();
    forge.drop_rule("required_status_checks", NEEDS);
    let found = run(&forge);
    one(&found, "doctor/needs-person-not-required");
    assert!(!rules(&found).contains(&"doctor/needs-person-stale"));
}

#[test]
fn needs_person_passes_only_when_every_bypass_actor_is_in_risk_people() {
    let without_people = POLICY.replace("  people:\n    - { actor_type: OrganizationAdmin }\n", "");
    let found = run_with(&Recorded::healthy(), &without_people);
    let f = one(&found, "doctor/needs-person-not-required");
    assert!(f.message.contains("OrganizationAdmin"), "{}", f.message);
    let empty = without_people.replace("risk:\n", "risk:\n  people: []\n");
    assert!(
        rules(&run_with(&Recorded::healthy(), &empty))
            .contains(&"doctor/needs-person-not-required")
    );

    let mut forge = Recorded::healthy();
    forge.bypass(
        NEEDS,
        json!([{ "actor_id": 7, "actor_type": "Team", "bypass_mode": "always" }]),
    );
    let found = run(&forge);
    one(&found, "doctor/needs-person-not-required");
    assert_eq!(
        one(&found, "doctor/review-bypassable").severity,
        Severity::Warning
    );
    let team = POLICY.replace(
        "{ actor_type: OrganizationAdmin }",
        "{ actor_type: Team, actor_id: 7 }",
    );
    assert!(run_with(&forge, &team).is_empty());
}

#[test]
fn a_needs_person_ruleset_holding_another_rule_is_needs_person_not_required() {
    let mut forge = Recorded::healthy();
    forge.edit(NEEDS, |r| {
        r["rules"]
            .as_array_mut()
            .unwrap()
            .push(json!({ "type": "required_linear_history" }));
    });
    let found = run(&forge);
    let f = one(&found, "doctor/needs-person-not-required");
    assert!(f.message.contains("other rules"));
}

#[test]
fn needs_person_without_strict_checks_or_a_merge_queue_is_stale() {
    let mut forge = Recorded::healthy();
    let loosen = |rules: &mut Value| {
        for r in rules.as_array_mut().unwrap() {
            if r["type"] == "required_status_checks" {
                r["parameters"]["strict_required_status_checks_policy"] = json!(false);
            }
        }
    };
    forge.edit(NEEDS, |r| loosen(&mut r["rules"]));
    assert_eq!(rules(&run(&forge)), ["doctor/needs-person-stale"]);
    forge.edit(RULES_PATH, |rules| {
        rules.as_array_mut().unwrap().push(json!({ "type": "merge_queue", "ruleset_source_type": "Repository", "ruleset_source": "acme/widgets", "ruleset_id": 1 }));
    });
    forge.edit(REVIEWS, |r| {
        r["rules"]
            .as_array_mut()
            .unwrap()
            .push(json!({ "type": "merge_queue" }))
    });
    assert!(run(&forge).is_empty());
}

#[test]
fn a_class_pattern_no_owned_line_covers_is_a_codeowners_gap() {
    let mut forge = Recorded::healthy();
    forge.codeowners(
        "/docs/ @acme/docs\n/.github/ @acme/maintainers\n/CODEOWNERS @acme/maintainers\n",
    );
    let found = run(&forge);
    let gaps: Vec<&str> = only(&found, "doctor/codeowners-gap")
        .iter()
        .map(|f| f.message.as_str())
        .collect();
    assert!(
        gaps.iter().any(|m| m.contains("`src/auth/**`")),
        "{gaps:#?}"
    );
    assert!(
        gaps.iter().any(|m| m.contains("`**/*.[tT][lL][aA]`")),
        "{gaps:#?}"
    );
    assert!(
        !gaps.iter().any(|m| m.contains("`.github/workflows/**`")),
        "{gaps:#?}"
    );
}

#[test]
fn a_released_built_in_pattern_is_not_a_class_pattern() {
    let mut forge = Recorded::healthy();
    forge.codeowners("/docs/ @acme/docs\n/CODEOWNERS @acme/maintainers\n");
    let gaps = |yaml: &str| -> Vec<String> {
        only(&run_with(&forge, yaml), "doctor/codeowners-gap")
            .iter()
            .map(|f| f.message.clone())
            .collect()
    };
    let workflows = |gaps: &[String]| gaps.iter().any(|m| m.contains("`.github/workflows/**`"));
    assert!(workflows(&gaps(POLICY)), "the floor is a class pattern");
    let released = POLICY.replace(
        "  default: routine\n",
        "  default: routine\n  release_builtin: [\".github/workflows/**\"]\n",
    );
    let found = gaps(&released);
    assert!(!workflows(&found), "{found:#?}");
    assert!(
        found.iter().any(|m| m.contains("`.garita/**`")),
        "{found:#?}"
    );
}

#[test]
fn a_later_line_with_no_owners_removes_ownership_unless_it_is_disjoint() {
    let mut forge = Recorded::healthy();
    forge.codeowners("* @acme/maintainers\n/src/ \n");
    let found = run(&forge);
    let auth = auth_gaps(&found);
    assert_eq!(auth.len(), 1, "{found:#?}");
    assert!(auth[0].contains("line 2"), "{}", auth[0]);

    forge.codeowners("* @acme/maintainers\n/website/ \n");
    assert!(auth_gaps(&run(&forge)).is_empty());

    forge.codeowners("* @acme/maintainers\n/src/auth/ @acme/security\n");
    assert!(auth_gaps(&run(&forge)).is_empty());

    forge.codeowners("* @acme/maintainers\n*.rs @acme/rust\n");
    let auth = auth_gaps(&run(&forge)).join("\n");
    assert!(auth.contains("with other owners"), "{auth}");
}

fn auth_gaps(found: &[Finding]) -> Vec<&str> {
    only(found, "doctor/codeowners-gap")
        .iter()
        .map(|f| f.message.as_str())
        .filter(|m| m.contains("`src/auth/**`"))
        .collect()
}

#[test]
fn a_default_class_that_needs_a_person_needs_an_owned_star_line() {
    let yaml = POLICY.replace("default: routine", "default: guarded");
    let mut forge = Recorded::healthy();
    forge.codeowners("/src/ @acme/maintainers\n/.github/ @acme/m\n/CODEOWNERS @acme/m\n/docs/CODEOWNERS @acme/m\n");
    let found = run_with(&forge, &yaml);
    assert!(
        only(&found, "doctor/codeowners-gap")
            .iter()
            .any(|f| f.message.contains("no match rule names")),
        "{found:#?}"
    );
    let unnamed = |found: &[Finding]| {
        only(found, "doctor/codeowners-gap")
            .iter()
            .filter(|f| f.message.contains("no match rule names"))
            .count()
    };
    forge.codeowners("* @acme/m\n/docs/ \n");
    assert_eq!(unnamed(&run_with(&forge, &yaml)), 0);
    forge.codeowners("* @acme/m\n/lib/ \n");
    assert_eq!(unnamed(&run_with(&forge, &yaml)), 1);
}

#[test]
fn lines_the_forge_ignores_are_codeowners_ignored_and_cover_nothing() {
    let mut forge = Recorded::healthy();
    forge.codeowners("* @acme/maintainers\n[Rr]eadme.md @acme/docs\n!src/ @acme/x\n\\#notes @acme/x\nbad-owner nobody\n");
    forge.set(
        "/repos/acme/widgets/codeowners/errors?ref=main",
        200,
        json!({ "errors": [ { "line": 6, "column": 11, "kind": "Unknown owner", "path": ".github/CODEOWNERS" } ] }),
    );
    forge.codeowners("* @acme/maintainers\n[Rr]eadme.md @acme/docs\n!src/ @acme/x\n\\#notes @acme/x\n\n/src/ nobody\n");
    let found = run(&forge);
    let ignored: Vec<&str> = only(&found, "doctor/codeowners-ignored")
        .iter()
        .map(|f| f.message.as_str())
        .collect();
    assert_eq!(ignored.len(), 4, "{ignored:#?}");
    assert!(ignored[3].contains("line 6") && ignored[3].contains("Unknown owner"));
    assert!(
        !rules(&found).contains(&"doctor/codeowners-gap"),
        "{found:#?}"
    );
}

#[test]
fn a_codeowners_file_over_3_mb_counts_as_absent() {
    let mut forge = Recorded::healthy();
    let mut text = "* @acme/maintainers\n".to_string();
    text.push_str(&"#".repeat(codeowners::MAX_BYTES));
    forge.codeowners(&text);
    let found = run(&forge);
    assert!(
        one(&found, "doctor/codeowners-ignored")
            .message
            .contains("3 MB")
    );
    assert!(rules(&found).contains(&"doctor/codeowners-gap"));
    assert!(rules(&found).contains(&"doctor/codeowners-unprotected"));
}

#[test]
fn every_codeowners_location_must_be_owned_and_need_a_person() {
    let yaml = POLICY.replace(
        "  protected: [\".github/CODEOWNERS\", \"CODEOWNERS\", \"docs/CODEOWNERS\"]\n",
        "  protected: [\".github/CODEOWNERS\", \"CODEOWNERS\"]\n",
    );
    let mut forge = Recorded::healthy();
    forge.codeowners("* @acme/maintainers\n/CODEOWNERS \n");
    let found = run_with(&forge, &yaml);
    let messages: Vec<&str> = only(&found, "doctor/codeowners-unprotected")
        .iter()
        .map(|f| f.message.as_str())
        .collect();
    assert_eq!(messages.len(), 2, "{messages:#?}");
    assert!(messages[0].starts_with("`CODEOWNERS`") && messages[0].contains("no owners"));
    assert!(
        messages[1].starts_with("`docs/CODEOWNERS`") && messages[1].contains("needs no person")
    );
}

#[test]
fn an_owned_path_no_class_needing_a_person_matches_is_drift() {
    let mut forge = Recorded::healthy();
    forge.codeowners("* @acme/maintainers\n/website/ @acme/web\n/docs/ \n");
    forge.edit("/repos/acme/widgets/git/trees/main?recursive=1", |v| {
        let tree = v["tree"].as_array_mut().unwrap();
        for path in [
            "website/index.html",
            "website/app.js",
            "docs/guide.md",
            "README.md",
        ] {
            tree.push(json!({ "path": path, "type": "blob" }));
        }
    });
    let found = run(&forge);
    let drift = only(&found, "doctor/codeowners-drift");
    assert_eq!(drift.len(), 2, "{found:#?}");
    assert!(drift[0].message.contains("line 1") && drift[0].message.contains("1 path(s)"));
    assert!(drift[1].message.contains("`/website/`") && drift[1].message.contains("2 path(s)"));
    assert_eq!(drift[1].severity, Severity::Error);
}

fn drifting() -> Recorded {
    let mut forge = Recorded::healthy();
    forge.codeowners("* @acme/maintainers\n/website/ @acme/web\n");
    forge.edit("/repos/acme/widgets/git/trees/main?recursive=1", |v| {
        let tree = v["tree"].as_array_mut().unwrap();
        tree.push(json!({ "path": "website/index.html", "type": "blob" }));
    });
    forge
}

fn drift_levels(yaml: &str) -> Vec<Severity> {
    let found = run_with(&drifting(), yaml);
    only(&found, "doctor/codeowners-drift")
        .iter()
        .map(|f| f.severity)
        .collect()
}

fn with_drift_level(level: &str) -> String {
    format!("{POLICY}doctor:\n  levels:\n    codeowners-drift: {level}\n")
}

#[test]
fn codeowners_drift_is_an_error_by_default() {
    assert_eq!(drift_levels(POLICY), [Severity::Error]);
}

#[test]
fn doctor_levels_sets_the_level_of_codeowners_drift_to_info_warning_or_error() {
    for (word, level) in [
        ("info", Severity::Info),
        ("warning", Severity::Warning),
        ("error", Severity::Error),
    ] {
        assert_eq!(drift_levels(&with_drift_level(word)), [level], "{word}");
    }
}

#[test]
fn codeowners_drift_stays_a_warning_under_enforce_false_unless_the_key_is_set() {
    let lax = POLICY.replace(
        "  default: routine\n",
        "  default: routine\n  enforce: false\n",
    );
    assert_eq!(drift_levels(&lax), [Severity::Warning]);
}

#[test]
fn an_explicit_drift_level_wins_over_the_enforce_derived_default() {
    let lax = POLICY.replace(
        "  default: routine\n",
        "  default: routine\n  enforce: false\n",
    );
    let lax_error = format!("{lax}doctor:\n  levels:\n    codeowners-drift: error\n");
    assert_eq!(drift_levels(&lax_error), [Severity::Error]);
    let strict_info = with_drift_level("info");
    assert_eq!(drift_levels(&strict_info), [Severity::Info]);
}

#[test]
fn a_drift_level_leaves_every_other_finding_at_its_own_level() {
    let mut forge = drifting();
    forge.drop_rule("deletion", REVIEWS);
    let found = run_with(&forge, &with_drift_level("info"));
    assert_eq!(
        one(&found, "doctor/branch-rewritable").severity,
        Severity::Error
    );
}

#[test]
fn actions_allowed_to_approve_is_actions_can_approve() {
    let mut forge = Recorded::healthy();
    forge.set(
        "/repos/acme/widgets/actions/permissions/workflow",
        200,
        json!({ "can_approve_pull_request_reviews": true }),
    );
    assert_eq!(rules(&run(&forge)), ["doctor/actions-can-approve"]);
}

#[test]
fn an_app_other_than_the_pinned_one_that_can_write_administration_is_a_warning() {
    let mut forge = Recorded::healthy();
    forge.edit("/orgs/acme/installations?per_page=100", |v| {
        v["total_count"] = json!(3);
        let list = v["installations"].as_array_mut().unwrap();
        list.push(json!({ "id": 12, "app_id": 55, "app_slug": "agent-app", "permissions": { "members": "write", "contents": "write" } }));
        list.push(json!({ "id": 13, "app_id": 56, "app_slug": "props", "permissions": { "repository_custom_properties": "write" } }));
    });
    let found = run(&forge);
    let f = one(&found, "doctor/rules-editable-by-app");
    assert_eq!(f.severity, Severity::Warning);
    assert!(f.message.contains("`agent-app`") && f.message.contains("members"));

    forge.edit(NEEDS, |r| {
        r["conditions"]["repository_property"] = json!({ "include": [] })
    });
    assert_eq!(only(&run(&forge), "doctor/rules-editable-by-app").len(), 2);
}

#[test]
fn an_observed_policy_lowers_errors_to_warnings_but_not_given_levels() {
    let observed = POLICY.replace("risk:\n", "risk:\n  enforce: false\n");
    let mut forge = Recorded::healthy();
    forge.drop_rule("pull_request", REVIEWS);
    let found = run_with(&forge, &observed);
    assert!(!found.is_empty());
    assert!(
        found.iter().all(|f| f.severity == Severity::Warning),
        "{found:#?}"
    );
}

#[test]
fn codeowners_last_matching_line_wins_and_is_case_sensitive() {
    let file = Codeowners::parse(
        "*.rs @acme/rust\n/src/ @acme/src\n/src/gen/ \ndocs/*.md @acme/docs # inline\n",
        &[],
    );
    assert_eq!(file.deciding("src/a.rs").unwrap().owners, ["@acme/src"]);
    assert_eq!(file.deciding("lib/a.rs").unwrap().owners, ["@acme/rust"]);
    assert!(!file.owns("src/gen/x.rs"));
    assert!(file.owns("docs/a.md"));
    assert!(!file.owns("docs/sub/a.md"));
    assert!(!file.owns("other/docs/a.md"));
    assert!(!file.owns("SRC/a.txt"));
    assert_eq!(file.deciding("docs/a.md").unwrap().owners, ["@acme/docs"]);
}

#[test]
fn codeowners_without_ranges_negation_or_escapes() {
    let file = Codeowners::parse(
        "* @acme/all\n[a]bc @acme/x\n!keep @acme/x\n\\#hash @acme/x\n",
        &[],
    );
    assert_eq!(file.deciding("abc").unwrap().owners, ["@acme/all"]);
    assert_eq!(file.deciding("keep").unwrap().owners, ["@acme/all"]);
    assert_eq!(file.deciding("#hash").unwrap().owners, ["@acme/all"]);
    assert_eq!(file.lines.iter().filter(|l| l.ignored.is_some()).count(), 3);
}

#[test]
fn coverage_is_decided_from_patterns_and_undecidable_is_a_gap() {
    let file = Codeowners::parse("*.md @b\n/src/ @a\n/lib/**/*.rs @c\n", &[]);
    assert_eq!(file.gap("src/**"), None);
    assert_eq!(file.gap("src/auth/{a,b}/**"), None);
    assert!(file.gap("**/*.md").unwrap().contains("later line 2"));
    assert_eq!(file.gap("docs/*.md"), None);
    assert!(file.gap("lib/**").is_some());
    assert!(file.gap("lib/**/*.rs").is_none());
    assert!(file.gap("lib/x/**/*.rs").is_some());
}

const ENVIRONMENT: &str = "/repos/acme/widgets/environments/garita-needs-person";
const ENVIRONMENT_POLICIES: &str =
    "/repos/acme/widgets/environments/garita-needs-person/deployment-branch-policies?per_page=100";

fn unpinned(found: &[Finding]) -> Vec<&str> {
    found
        .iter()
        .filter(|f| f.rule == "doctor/status-unpinned")
        .inspect(|f| assert_eq!(f.severity, Severity::Warning, "{}", f.message))
        .map(|f| f.message.as_str())
        .collect()
}

#[test]
fn who_posts_the_status_carries_a_warning_while_the_app_is_not_configured() {
    let found = judge(
        &Recorded::healthy(),
        &main(),
        &policy(POLICY),
        &doctor(POLICY),
    );
    let warned = unpinned(&found);
    assert_eq!(warned.len(), 1, "{found:#?}");
    assert!(
        warned[0].contains("`doctor.needs_person_app` is not set"),
        "{}",
        warned[0]
    );
    let observing = POLICY.replace("risk:\n", "risk:\n  enforce: false\n");
    let found = judge(
        &Recorded::healthy(),
        &main(),
        &policy(&observing),
        &doctor(&observing),
    );
    assert_eq!(unpinned(&found).len(), 1);
}

#[test]
fn a_garita_status_pinned_to_no_app_or_to_github_actions_is_status_unpinned() {
    for (pin, says) in [
        (Value::Null, "pinned to no App"),
        (json!(15368), "GitHub Actions"),
    ] {
        let mut forge = Recorded::healthy();
        forge.edit(NEEDS, |r| {
            r["rules"][0]["parameters"]["required_status_checks"][0]["integration_id"] =
                pin.clone();
        });
        let found = run(&forge);
        let warned = unpinned(&found);
        assert_eq!(warned.len(), 1, "{found:#?}");
        assert!(warned[0].contains(says), "{}", warned[0]);
        assert!(
            warned[0].contains("`garita/needs-person`, required by ruleset `needs person` (2)")
        );
    }
}

fn needs_person_app(id: u64) -> String {
    format!("{POLICY}\ndoctor:\n  needs_person_app: {id}\n")
}

fn pin_needs_person(forge: &mut Recorded, pin: Value) {
    forge.edit(NEEDS, |r| {
        r["rules"][0]["parameters"]["required_status_checks"][0]["integration_id"] = pin;
    });
}

#[test]
fn a_pin_to_the_configured_needs_person_app_passes() {
    let yaml = needs_person_app(9001);
    let found = judge(
        &Recorded::healthy(),
        &main(),
        &policy(&yaml),
        &doctor(&yaml),
    );
    let warned = unpinned(&found);
    assert_eq!(warned.len(), 1, "{found:#?}");
    assert!(!warned[0].contains("is not set"), "{}", warned[0]);
    assert!(!warned[0].contains("open question 5"), "{}", warned[0]);
    assert!(run_with(&Recorded::healthy(), &yaml).is_empty());
}

#[test]
fn a_pin_to_another_app_or_none_is_status_unpinned_when_the_app_is_configured() {
    let yaml = needs_person_app(6_220_299);
    for (pin, found_says) in [
        (json!(9001), "9001"),
        (json!(15368), "15368"),
        (Value::Null, "no App"),
    ] {
        let mut forge = Recorded::healthy();
        pin_needs_person(&mut forge, pin);
        let found = run_with(&forge, &yaml);
        let warned = unpinned(&found);
        assert_eq!(warned.len(), 1, "{found:#?}");
        assert!(warned[0].contains("6220299"), "{}", warned[0]);
        assert!(warned[0].contains(found_says), "{}", warned[0]);
        assert!(warned[0].contains("`garita/needs-person`"), "{}", warned[0]);
    }
}

#[test]
fn another_garita_status_is_not_judged_against_the_needs_person_app() {
    let yaml = needs_person_app(6_220_299);
    let mut forge = Recorded::healthy();
    pin_needs_person(&mut forge, json!(6_220_299));
    forge.edit(NEEDS, |r| {
        let checks = r["rules"][0]["parameters"]["required_status_checks"]
            .as_array_mut()
            .unwrap();
        checks.push(json!({ "context": "garita/other", "integration_id": 9001 }));
    });
    let found = run_with(&forge, &yaml);
    assert!(unpinned(&found).is_empty(), "{found:#?}");
}

#[test]
fn a_branch_protection_pin_is_judged_against_the_configured_needs_person_app() {
    let protection = |app: u64| {
        json!({
            "required_status_checks": {
                "strict": true,
                "checks": [{ "context": "garita/needs-person", "app_id": app }],
            },
            "enforce_admins": { "enabled": true },
            "allow_force_pushes": { "enabled": false },
            "allow_deletions": { "enabled": false },
        })
    };
    let path = "/repos/acme/widgets/branches/main/protection";
    let yaml = needs_person_app(6_220_299);
    let mut forge = Recorded::healthy();
    pin_needs_person(&mut forge, json!(6_220_299));
    forge.set(path, 200, protection(6_220_299));
    assert!(unpinned(&run_with(&forge, &yaml)).is_empty());
    forge.set(path, 200, protection(42));
    let found = run_with(&forge, &yaml);
    let warned = unpinned(&found);
    assert_eq!(warned.len(), 1, "{found:#?}");
    assert!(warned[0].contains("branch protection"), "{}", warned[0]);
    assert!(warned[0].contains("42"), "{}", warned[0]);
}

#[test]
fn without_needs_person_app_any_app_but_actions_passes_and_the_warning_says_why() {
    let mut forge = Recorded::healthy();
    pin_needs_person(&mut forge, json!(123));
    let found = judge(&forge, &main(), &policy(POLICY), &doctor(POLICY));
    let warned = unpinned(&found);
    assert_eq!(warned.len(), 1, "{found:#?}");
    assert!(
        warned[0].contains("`doctor.needs_person_app` is not set"),
        "{}",
        warned[0]
    );
    assert!(!warned[0].contains("open question 5"), "{}", warned[0]);
}

#[test]
fn a_garita_status_in_branch_protection_without_an_app_is_status_unpinned() {
    let mut forge = Recorded::healthy();
    forge.set(
        "/repos/acme/widgets/branches/main/protection",
        200,
        json!({
            "required_status_checks": {
                "strict": true,
                "checks": [{ "context": "garita/needs-person", "app_id": null }],
            },
            "enforce_admins": { "enabled": true },
            "allow_force_pushes": { "enabled": false },
            "allow_deletions": { "enabled": false },
        }),
    );
    let found = run(&forge);
    let warned = unpinned(&found);
    assert_eq!(warned.len(), 1, "{found:#?}");
    assert!(
        warned[0].contains("required by branch protection"),
        "{}",
        warned[0]
    );
}

#[test]
fn an_environment_that_admits_more_than_the_target_is_status_unpinned() {
    let cases: [(&str, u16, Value, &str); 6] = [
        (ENVIRONMENT, 404, json!({}), "there is no environment"),
        (ENVIRONMENT, 403, json!({}), "cannot be read"),
        (
            ENVIRONMENT,
            200,
            json!({ "deployment_branch_policy": null }),
            "has no deployment-branch policy",
        ),
        (
            ENVIRONMENT,
            200,
            json!({ "deployment_branch_policy": { "protected_branches": true, "custom_branch_policies": false } }),
            "does not limit its deployments",
        ),
        (
            ENVIRONMENT_POLICIES,
            200,
            json!({ "total_count": 1, "branch_policies": [{ "name": "*", "type": "branch" }] }),
            "admits the branch pattern `*`",
        ),
        (
            ENVIRONMENT_POLICIES,
            200,
            json!({ "total_count": 2, "branch_policies": [{ "name": "main", "type": "branch" }, { "name": "dev", "type": "branch" }] }),
            "has 2 branch policies",
        ),
    ];
    for (path, status, body, says) in cases {
        let mut forge = Recorded::healthy();
        forge.set(path, status, body);
        let found = run(&forge);
        let warned = unpinned(&found);
        assert_eq!(warned.len(), 1, "{says}: {found:#?}");
        assert!(warned[0].contains(says), "{}", warned[0]);
    }
    let mut forge = Recorded::healthy();
    forge.set(
        ENVIRONMENT_POLICIES,
        200,
        json!({ "total_count": 1, "branch_policies": [{ "name": "main", "type": "tag" }] }),
    );
    assert!(unpinned(&run(&forge))[0].contains("tag pattern"));
    forge.set(
        ENVIRONMENT_POLICIES,
        200,
        json!({ "total_count": 1, "branch_policies": [{ "name": "main" }] }),
    );
    let found = run(&forge);
    let warned = unpinned(&found);
    assert_eq!(warned.len(), 1, "{warned:#?}");
    assert!(warned[0].contains("no type"), "{}", warned[0]);
}
