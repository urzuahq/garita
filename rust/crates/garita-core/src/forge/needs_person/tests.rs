use std::cell::RefCell;
use std::collections::BTreeMap;

use serde_json::{Value, json};

use super::*;
use crate::forge::Reply;

const PULL: &str = include_str!("../../../tests/fixtures/forge/pull.json");
const PR: &str = "/repos/acme/widgets/pulls/7";
const REVIEWS: &str = "/repos/acme/widgets/pulls/7/reviews?per_page=100&page=1";
const MEMBERS: &str = "/orgs/acme/teams/deciders/members?per_page=100&page=1";
const ACTIVITY: &str = "/repos/acme/widgets/activity?ref=refs%2Fheads%2Ffeature&per_page=100";
const OLD: &str = "0f1e2d3c4b5a69788796a5b4c3d2e1f00f1e2d3c";

/// GitHub's answers, recorded; a path nobody recorded fails as the network would.
struct Recorded {
    get: BTreeMap<String, (u16, Value)>,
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
        Reply::Failed(format!("nothing recorded for {path}"))
    }
}

fn recorded() -> Recorded {
    let v: Value = serde_json::from_str(PULL).unwrap();
    let get = v["get"]
        .as_object()
        .unwrap()
        .iter()
        .map(|(path, r)| {
            let status = u16::try_from(r["status"].as_u64().unwrap()).unwrap();
            (path.clone(), (status, r["body"].clone()))
        })
        .collect();
    Recorded {
        get,
        asked: RefCell::new(Vec::new()),
    }
}

fn head() -> String {
    let v: Value = serde_json::from_str(PULL).unwrap();
    v["head"].as_str().unwrap().to_string()
}

impl Recorded {
    fn set(&mut self, path: &str, status: u16, body: Value) -> &mut Self {
        self.get.insert(path.to_string(), (status, body));
        self
    }

    fn reviews(&mut self, reviews: Value) -> &mut Self {
        self.set(REVIEWS, 200, reviews)
    }

    fn pr(&self) -> PullRequest {
        let reader = Reader {
            forge: self,
            owner: "acme",
            repo: "widgets",
        };
        reader.pull_request(7).unwrap()
    }

    fn judged(&self, needs: &[Need]) -> Judgement {
        judge(self, "acme", "widgets", &self.pr(), needs)
    }
}

fn review(id: u64, login: &str, kind: &str, state: &str, commit: &str) -> Value {
    json!({
        "id": id * 10,
        "user": { "id": id, "login": login, "type": kind },
        "state": state,
        "commit_id": commit,
    })
}

fn approved(id: u64, login: &str) -> Value {
    review(id, login, "User", "APPROVED", &head())
}

fn deciders() -> Vec<Need> {
    vec![Need::Group {
        group: "deciders".into(),
        from: "docs/adr/ADR-1.md moving to Accepted".into(),
        logins: Vec::new(),
    }]
}

fn rules(j: &Judgement) -> Vec<&str> {
    j.findings.iter().map(|f| f.rule.as_str()).collect()
}

fn unmet_because(j: &Judgement, text: &str) {
    assert!(!j.success, "{j:#?}");
    assert_eq!(j.state(), "failure");
    let f = j
        .findings
        .iter()
        .find(|f| f.rule == "needs-person/group-unmet")
        .unwrap_or_else(|| panic!("{j:#?}"));
    assert_eq!(f.severity, Severity::Error);
    assert!(f.message.contains(text), "{}", f.message);
}

#[test]
fn an_approval_at_the_head_from_a_member_meets_the_group() {
    let mut forge = recorded();
    forge.reviews(json!([approved(201, "decider")]));
    let j = forge.judged(&deciders());
    assert!(j.success, "{j:#?}");
    assert_eq!(rules(&j), ["needs-person/group-met"]);
    assert!(j.findings[0].message.contains("`decider`"));
    assert_eq!(
        j.fields(),
        [
            ("state", "success"),
            ("context", "garita/needs-person"),
            (
                "description",
                "every need garita/needs-person covers is met"
            ),
        ]
    );
}

#[test]
fn an_approval_github_reports_as_dismissed_does_not_count() {
    let mut forge = recorded();
    forge.reviews(json!([review(
        201,
        "decider",
        "User",
        "DISMISSED",
        &head()
    )]));
    unmet_because(&forge.judged(&deciders()), "no approval at the head");
}

#[test]
fn a_stale_approval_of_an_earlier_commit_does_not_count() {
    let mut forge = recorded();
    forge.reviews(json!([review(201, "decider", "User", "APPROVED", OLD)]));
    unmet_because(&forge.judged(&deciders()), "no approval at the head");
}

#[test]
fn an_approval_from_the_author_does_not_count_though_the_author_is_a_member() {
    let mut forge = recorded();
    forge.reviews(json!([approved(101, "author")]));
    unmet_because(&forge.judged(&deciders()), "`author` (the author)");
}

#[test]
fn an_approval_from_an_account_outside_the_group_does_not_count() {
    let mut forge = recorded();
    forge.reviews(json!([approved(555, "outsider")]));
    unmet_because(&forge.judged(&deciders()), "`outsider` (not a member)");
}

#[test]
fn an_approval_from_the_pusher_of_the_head_does_not_count() {
    let mut forge = recorded();
    forge.reviews(json!([approved(301, "pusher")]));
    unmet_because(
        &forge.judged(&deciders()),
        "`pusher` (the pusher of the head)",
    );
}

#[test]
fn the_status_says_a_members_approval_is_passed_over_for_pushing_the_head_and_what_clears_it() {
    let login = "p".repeat(39);
    let mut forge = recorded();
    forge.reviews(json!([approved(301, &login)]));
    let j = forge.judged(&deciders());
    let shown = format!(
        "`{login}` approved but pushed the head, so it does not count; push from another account, then approve again"
    );
    assert!(j.description.starts_with(&shown), "{}", j.description);
    assert!(j.description.chars().count() <= DESCRIPTION_MAX);
}

#[test]
fn a_pusher_outside_the_group_is_not_told_to_approve_again() {
    let mut forge = recorded();
    forge.reviews(json!([approved(301, "pusher")]));
    let j = forge.judged(&[Need::Group {
        group: "deciders".into(),
        from: "docs/adr/ADR-1.md moving to Accepted".into(),
        logins: vec!["decider".into()],
    }]);
    assert!(!j.success);
    assert!(
        !j.description.contains("approve again"),
        "{}",
        j.description
    );
}

#[test]
fn an_approval_from_a_bot_does_not_count_though_the_bot_is_a_member() {
    let mut forge = recorded();
    forge.reviews(json!([review(
        401,
        "helper[bot]",
        "Bot",
        "APPROVED",
        &head()
    )]));
    unmet_because(&forge.judged(&deciders()), "`helper[bot]` (a bot)");
}

#[test]
fn a_later_request_for_changes_takes_the_approval_away_and_a_comment_does_not() {
    let mut forge = recorded();
    forge.reviews(json!([
        approved(201, "decider"),
        review(201, "decider", "User", "CHANGES_REQUESTED", &head()),
    ]));
    unmet_because(&forge.judged(&deciders()), "no approval at the head");
    forge.reviews(json!([
        approved(201, "decider"),
        review(201, "decider", "User", "COMMENTED", &head()),
        review(201, "decider", "User", "PENDING", &head()),
    ]));
    assert!(forge.judged(&deciders()).success);
}

#[test]
fn a_later_review_requesting_changes_or_dismissed_on_an_earlier_commit_takes_the_approval_away() {
    let mut forge = recorded();
    for state in ["CHANGES_REQUESTED", "DISMISSED"] {
        forge.reviews(json!([
            approved(201, "decider"),
            review(201, "decider", "User", state, OLD),
        ]));
        unmet_because(&forge.judged(&deciders()), "no approval at the head");
    }
}

#[test]
fn an_approval_at_the_head_after_a_request_for_changes_on_an_earlier_commit_counts() {
    let mut forge = recorded();
    forge.reviews(json!([
        review(201, "decider", "User", "CHANGES_REQUESTED", OLD),
        approved(201, "decider"),
    ]));
    assert!(forge.judged(&deciders()).success);
}

#[test]
fn a_review_whose_account_cannot_be_read_fills_nothing() {
    let mut forge = recorded();
    forge.reviews(json!([{ "user": null, "state": "APPROVED", "commit_id": head() }]));
    unmet_because(&forge.judged(&deciders()), "no approval at the head");
}

#[test]
fn every_failed_read_leaves_the_group_unmet() {
    let cases: [(&str, u16, Value, &str); 5] = [
        (REVIEWS, 500, json!({}), "HTTP 500"),
        (
            MEMBERS,
            404,
            json!({ "message": "Not Found" }),
            "members cannot be read",
        ),
        (MEMBERS, 200, json!([]), "has no members"),
        (MEMBERS, 403, json!({ "message": "Forbidden" }), "HTTP 403"),
        (ACTIVITY, 200, json!([]), "no push of the head"),
    ];
    for (path, status, body, why) in cases {
        let mut forge = recorded();
        forge.reviews(json!([approved(201, "decider")]));
        forge.set(path, status, body);
        unmet_because(&forge.judged(&deciders()), why);
    }
    let mut forge = recorded();
    forge.reviews(json!([approved(201, "decider")]));
    forge.get.remove(ACTIVITY);
    unmet_because(&forge.judged(&deciders()), "nothing recorded");
}

#[test]
fn reviews_that_page_past_the_limit_leave_the_group_unmet() {
    let mut forge = recorded();
    let page: Vec<Value> = (0..100).map(|i| approved(1000 + i, "someone")).collect();
    for n in 1..=10 {
        forge.set(
            &REVIEWS.replace("&page=1", &format!("&page={n}")),
            200,
            Value::Array(page.clone()),
        );
    }
    unmet_because(&forge.judged(&deciders()), "more than 1000 entries");
}

#[test]
fn a_member_and_an_approval_on_a_second_page_are_counted() {
    let mut forge = recorded();
    let others: Vec<Value> = (0..100)
        .map(|i| json!({ "id": 5000 + i, "login": "other", "type": "User" }))
        .collect();
    forge.set(MEMBERS, 200, Value::Array(others));
    forge.set(
        &MEMBERS.replace("&page=1", "&page=2"),
        200,
        json!([{ "id": 201, "login": "decider", "type": "User" }]),
    );
    let comments: Vec<Value> = (0..100)
        .map(|i| review(3000 + i, "commenter", "User", "COMMENTED", &head()))
        .collect();
    forge.reviews(Value::Array(comments));
    forge.set(
        &REVIEWS.replace("&page=1", "&page=2"),
        200,
        json!([approved(201, "decider")]),
    );
    let j = forge.judged(&deciders());
    assert!(j.success, "{j:#?}");
    assert_eq!(rules(&j), ["needs-person/group-met"]);
}

#[test]
fn a_head_branch_in_a_fork_has_no_readable_pusher() {
    let mut forge = recorded();
    forge.reviews(json!([approved(201, "decider")]));
    let mut pr = forge.get[PR].1.clone();
    pr["head"]["repo"]["full_name"] = json!("someone/widgets");
    forge.set(PR, 200, pr);
    unmet_because(&forge.judged(&deciders()), "is in a fork");
}

#[test]
fn a_need_with_no_static_path_fails_with_every_approval_in_place() {
    let needs = [
        (
            Need::Escalation(
                "test-weakening/assertion-removed in tests/a.rs raises the class to `guarded`"
                    .into(),
            ),
            "needs-person/escalation",
        ),
        (
            Need::Unreadable(".garita/config.yaml at the merge base is not a valid config".into()),
            "needs-person/class-unreadable",
        ),
        (
            Need::NoMergeBase("`main` shares no history with HEAD".into()),
            "needs-person/no-merge-base",
        ),
        (
            Need::OldPath {
                path: "src/auth/login.rs".into(),
                class: "guarded".into(),
            },
            "needs-person/old-path",
        ),
        (
            Need::BaseStricter {
                class: "guarded".into(),
            },
            "needs-person/base-stricter",
        ),
    ];
    for (need, rule) in needs {
        let mut forge = recorded();
        forge.reviews(json!([approved(201, "decider"), approved(202, "another")]));
        let mut all = deciders();
        all.push(need);
        let j = forge.judged(&all);
        assert!(!j.success, "{j:#?}");
        assert!(rules(&j).contains(&rule), "{j:#?}");
        assert!(rules(&j).contains(&"needs-person/group-met"), "{j:#?}");
        assert!(j.description.chars().count() <= 140, "{}", j.description);
    }
}

#[test]
fn with_no_need_it_covers_the_status_passes_and_reads_no_approvals() {
    let forge = recorded();
    let pr = forge.pr();
    forge.asked.borrow_mut().clear();
    let j = judge(&forge, "acme", "widgets", &pr, &[]);
    assert!(j.success);
    assert_eq!(rules(&j), ["needs-person/forge-reviews"]);
    assert!(
        forge.asked.borrow().is_empty(),
        "{:?}",
        forge.asked.borrow()
    );
}

#[test]
fn a_group_in_another_organization_is_read_there() {
    let mut forge = recorded();
    forge.reviews(json!([approved(201, "decider")]));
    let members = forge.get[MEMBERS].clone();
    forge.get.insert(
        "/orgs/example/teams/leads/members?per_page=100&page=1".into(),
        members,
    );
    let need = Need::Group {
        group: "example/leads".into(),
        from: "x".into(),
        logins: Vec::new(),
    };
    assert!(forge.judged(&[need]).success);
}

fn listed(logins: &[&str]) -> Vec<Need> {
    vec![Need::Group {
        group: "maintainers".into(),
        from: "`diff.decider-required` in `.garita/config.yaml`".into(),
        logins: logins.iter().map(ToString::to_string).collect(),
    }]
}

#[test]
fn a_listed_login_meets_the_group_and_no_team_is_read() {
    let mut forge = recorded();
    forge.reviews(json!([approved(777, "Outsider")]));
    let j = forge.judged(&listed(&["someone", "outsider"]));
    assert!(j.success, "{j:#?}");
    assert_eq!(rules(&j), ["needs-person/group-met"]);
    assert!(j.findings[0].message.contains("`Outsider`"));
    let asked = forge.asked.borrow();
    assert!(!asked.iter().any(|p| p.contains("/teams/")), "{asked:?}");
}

#[test]
fn a_member_of_a_team_of_that_name_is_not_a_listed_login() {
    let mut forge = recorded();
    let need = |logins: &[&str]| {
        vec![Need::Group {
            group: "deciders".into(),
            from: "x".into(),
            logins: logins.iter().map(ToString::to_string).collect(),
        }]
    };
    forge.reviews(json!([approved(201, "decider")]));
    assert!(forge.judged(&need(&[])).success);
    unmet_because(
        &forge.judged(&need(&["someone"])),
        "`decider` (not a member)",
    );
    unmet_because(
        &forge.judged(&need(&["decider2", "decid"])),
        "(not a member)",
    );
}

#[test]
fn a_listed_bot_author_or_last_pusher_does_not_meet_the_group() {
    let pr = recorded().pr();
    let mut forge = recorded();
    forge.reviews(json!([approved(pr.author.id, &pr.author.login)]));
    unmet_because(&forge.judged(&listed(&[&pr.author.login])), "(the author)");

    let mut forge = recorded();
    forge.reviews(json!([review(
        9,
        "helper[bot]",
        "Bot",
        "APPROVED",
        &head()
    )]));
    unmet_because(&forge.judged(&listed(&["helper[bot]"])), "(a bot)");

    let forge = recorded();
    let reader = Reader {
        forge: &forge,
        owner: "acme",
        repo: "widgets",
    };
    let pusher = reader.pusher(&pr).unwrap();
    let mut forge = recorded();
    forge.reviews(json!([approved(pusher.id, &pusher.login)]));
    let j = forge.judged(&listed(&[&pusher.login]));
    assert!(!j.success, "{j:#?}");
}

#[test]
fn a_listed_login_needs_a_current_approval_of_the_head() {
    for (state, commit) in [
        ("APPROVED", OLD.to_string()),
        ("DISMISSED", head()),
        ("CHANGES_REQUESTED", head()),
        ("COMMENTED", head()),
    ] {
        let mut forge = recorded();
        forge.reviews(json!([review(201, "decider", "User", state, &commit)]));
        unmet_because(
            &forge.judged(&listed(&["decider"])),
            "no approval at the head",
        );
    }
}

#[test]
fn each_group_named_must_be_met() {
    let mut forge = recorded();
    forge.reviews(json!([approved(201, "decider")]));
    let mut needs = listed(&["decider"]);
    needs.extend(listed(&["someone"]));
    let j = forge.judged(&needs);
    assert!(!j.success, "{j:#?}");
    assert_eq!(
        rules(&j),
        ["needs-person/group-met", "needs-person/group-unmet"]
    );
}

#[test]
fn every_rule_raised_is_listed() {
    let source = include_str!("../needs_person.rs");
    for (at, _) in source.match_indices("\"needs-person/") {
        let id = &source[at + 1..];
        let id = &id[..id.find('"').unwrap()];
        assert!(RULES.contains(&id), "{id} is not in RULES");
    }
}
