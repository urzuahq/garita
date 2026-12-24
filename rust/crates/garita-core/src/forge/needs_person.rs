//! RFC-11 §6: whether every need `garita/needs-person` covers is met. A need with no static
//! path is never met (open question 1); a content-based need, "needs group X", is met by an
//! approval GitHub reports at the head from a member of X (§1, decision 784): one of the logins
//! the need lists, or of GitHub's team X when it lists none. Every read that fails leaves the need
//! unmet.

use std::collections::BTreeMap;

use super::github::{Account, PullRequest, Reader, Review, Unreadable};
use super::{Forge, NEEDS_PERSON, finding};
use crate::report::{Finding, Severity};

/// Every finding id the poster raises: garita's extended contract (RFC-1 §5).
pub const RULES: [&str; 10] = [
    "needs-person/escalation",
    "needs-person/class-unreadable",
    "needs-person/no-merge-base",
    "needs-person/old-path",
    "needs-person/base-stricter",
    "needs-person/group-unmet",
    "needs-person/group-met",
    "needs-person/forge-reviews",
    "needs-person/base-differs",
    "needs-person/success-withheld",
];

/// GitHub's limit on a commit status's description.
const DESCRIPTION_MAX: usize = 140;

const PUSHER: &str = "the pusher of the head";

/// One need the status covers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Need {
    /// An RFC-7 escalation to a class that needs a person.
    Escalation(String),
    /// A class garita cannot read, or a forge or git read the judgment needs that failed.
    Unreadable(String),
    NoMergeBase(String),
    /// The class needs a person only through the old path of a renamed or deleted file.
    OldPath {
        path: String,
        class: String,
    },
    /// The merge base's policy needs a person and the target tip's does not.
    BaseStricter {
        class: String,
    },
    /// "needs group X", from the finding that raised it.
    Group {
        group: String,
        from: String,
        /// Who is in it; empty when it is a GitHub team.
        logins: Vec<String>,
    },
    /// "needs group X" with fields garita does not understand, such as a count.
    GroupUnsupported {
        group: String,
        from: String,
        fields: Vec<String>,
    },
}

impl Need {
    fn unmet(&self) -> (&'static str, String) {
        match self {
            Need::Escalation(what) => (
                "needs-person/escalation",
                format!(
                    "{what}; approvals never meet an escalation while RFC-11 open question 1 is open"
                ),
            ),
            Need::Unreadable(why) => (
                "needs-person/class-unreadable",
                format!("the change cannot be judged, so it needs a person: {why}"),
            ),
            Need::NoMergeBase(why) => (
                "needs-person/no-merge-base",
                format!(
                    "the change has no merge base with the target, so it needs a person: {why}"
                ),
            ),
            Need::OldPath { path, class } => (
                "needs-person/old-path",
                format!(
                    "class `{class}` needs a person only through `{path}`, the old path of a file the change renames or deletes, and whether the forge asks its owners is not settled"
                ),
            ),
            Need::BaseStricter { class } => (
                "needs-person/base-stricter",
                format!(
                    "the merge base's policy puts the change in class `{class}`, which needs a person, and the target tip's does not, so the forge's rules checked against the tip may not cover it"
                ),
            ),
            Need::Group { group, from, .. } => (
                "needs-person/group-unmet",
                format!("{from} needs group `{group}`"),
            ),
            Need::GroupUnsupported {
                group,
                from,
                fields,
            } => (
                "needs-person/group-unmet",
                format!(
                    "{from} needs group `{group}` with {}, which garita does not understand while RFC-11 open question 1 is open, so approvals do not meet it",
                    fields
                        .iter()
                        .map(|f| format!("`{f}`"))
                        .collect::<Vec<_>>()
                        .join(", ")
                ),
            ),
        }
    }
}

/// The status to post and the findings that explain it.
#[derive(Debug, Clone, PartialEq)]
pub struct Judgement {
    pub success: bool,
    pub description: String,
    pub findings: Vec<Finding>,
}

impl Judgement {
    pub fn state(&self) -> &'static str {
        if self.success { "success" } else { "failure" }
    }

    /// The fields of the commit status that states it.
    pub fn fields(&self) -> [(&'static str, &str); 3] {
        [
            ("state", self.state()),
            ("context", NEEDS_PERSON),
            ("description", &self.description),
        ]
    }
}

/// Judges `needs` for `pr`, reading approvals only when a need is a group's.
pub fn judge(
    forge: &dyn Forge,
    owner: &str,
    repo: &str,
    pr: &PullRequest,
    needs: &[Need],
) -> Judgement {
    let reader = Reader { forge, owner, repo };
    let mut findings = Vec::new();
    let mut groups = Vec::new();
    for need in needs {
        match need {
            Need::Group {
                group,
                from,
                logins,
            } => groups.push((group.as_str(), from.as_str(), logins.as_slice())),
            other => {
                let (rule, message) = other.unmet();
                findings.push(finding(Severity::Error, rule, message));
            }
        }
    }
    if !groups.is_empty() {
        findings.extend(groups_met(&reader, pr, &groups));
    }
    if needs.is_empty() {
        findings.push(finding(
            Severity::Info,
            "needs-person/forge-reviews",
            "no need the status covers: any person the change needs is asked for by the forge's required reviews on its paths, which garita does not count".to_string(),
        ));
    }
    let unmet = findings.iter().find(|f| f.severity == Severity::Error);
    let description = match unmet {
        None => "every need garita/needs-person covers is met".to_string(),
        Some(f) => shorten(&f.message),
    };
    Judgement {
        success: unmet.is_none(),
        description,
        findings,
    }
}

fn shorten(text: &str) -> String {
    if text.chars().count() <= DESCRIPTION_MAX {
        return text.to_string();
    }
    let mut out: String = text.chars().take(DESCRIPTION_MAX - 1).collect();
    out.push('…');
    out
}

/// Why an account's approval does not fill a group, or `None` when it may.
fn excluded(account: &Account, pr: &PullRequest, pusher: &Account) -> Option<&'static str> {
    if account.bot {
        Some("a bot")
    } else if account.id == pr.author.id {
        Some("the author")
    } else if account.id == pusher.id {
        Some(PUSHER)
    } else {
        None
    }
}

/// The accounts whose latest review approves the head, in the order they first reviewed. A
/// review GitHub reports as dismissed, or a later request for changes on any commit, takes a
/// user's approval away; comments and pending reviews decide nothing, as on GitHub.
fn approving<'a>(reviews: &'a [Review], head: &str) -> Vec<&'a Account> {
    let mut latest: BTreeMap<u64, (usize, &Account, &Review)> = BTreeMap::new();
    for (at, review) in reviews.iter().enumerate() {
        let Some(user) = &review.user else {
            continue;
        };
        if matches!(review.state.as_str(), "COMMENTED" | "PENDING") {
            continue;
        }
        let first = latest.get(&user.id).map_or(at, |(first, _, _)| *first);
        latest.insert(user.id, (first, user, review));
    }
    let mut out: Vec<(usize, &Account)> = latest
        .into_values()
        .filter(|(_, _, r)| r.state == "APPROVED" && r.commit_id.as_deref() == Some(head))
        .map(|(first, user, _)| (first, user))
        .collect();
    out.sort_by_key(|(first, _)| *first);
    out.into_iter().map(|(_, user)| user).collect()
}

/// Who may fill a group.
enum Members<'a> {
    Team(Vec<u64>),
    Logins(&'a [String]),
}

impl Members<'_> {
    /// GitHub's logins are the same in any ASCII case.
    fn contains(&self, account: &Account) -> bool {
        match self {
            Members::Team(ids) => ids.contains(&account.id),
            Members::Logins(logins) => logins
                .iter()
                .any(|l| l.eq_ignore_ascii_case(&account.login)),
        }
    }
}

fn groups_met(
    reader: &Reader<'_>,
    pr: &PullRequest,
    groups: &[(&str, &str, &[String])],
) -> Vec<Finding> {
    let unmet = |group: &str, from: &str, why: &str| {
        finding(
            Severity::Error,
            "needs-person/group-unmet",
            format!("{from} needs group `{group}`, which is not met: {why}"),
        )
    };
    let read = reader
        .reviews(pr.number)
        .and_then(|reviews| Ok((reviews, reader.pusher(pr)?)));
    let (reviews, pusher) = match read {
        Ok(read) => read,
        Err(Unreadable(why)) => {
            return groups
                .iter()
                .map(|(g, from, _)| unmet(g, from, &why))
                .collect();
        }
    };
    let approvals = approving(&reviews, &pr.head_sha);
    let mut teams: BTreeMap<&str, Result<Vec<u64>, String>> = BTreeMap::new();
    let mut out = Vec::new();
    for (group, from, logins) in groups {
        let team = || {
            let (org, slug) = group.split_once('/').unwrap_or((reader.owner, group));
            match reader.team_members(org, slug) {
                Ok(ids) if ids.is_empty() => Err(format!("the team `{group}` has no members")),
                Ok(ids) => Ok(ids),
                Err(Unreadable(why)) => Err(format!("its members cannot be read: {why}")),
            }
        };
        let members = if logins.is_empty() {
            match teams.entry(group).or_insert_with(team) {
                Ok(ids) => Members::Team(ids.clone()),
                Err(why) => {
                    out.push(unmet(group, from, why));
                    continue;
                }
            }
        } else {
            Members::Logins(logins)
        };
        let mut passed_over = Vec::new();
        let mut filled = Vec::new();
        let mut pushed = None;
        for account in &approvals {
            let why = excluded(account, pr, &pusher);
            if why == Some(PUSHER) && members.contains(account) {
                pushed = Some(&account.login);
            }
            match why {
                Some(why) => passed_over.push(format!("`{}` ({why})", account.login)),
                None if !members.contains(account) => {
                    passed_over.push(format!("`{}` (not a member)", account.login));
                }
                None => filled.push(format!("`{}`", account.login)),
            }
        }
        if filled.is_empty() {
            let why = if passed_over.is_empty() {
                format!("no approval at the head {}", pr.head_sha)
            } else {
                format!(
                    "no approval at the head from a member; passed over {}",
                    passed_over.join(", ")
                )
            };
            let mut unmet = unmet(group, from, &why);
            // The status shows only the start of the message, so what clears the need leads it.
            if let Some(login) = pushed {
                unmet.message = format!(
                    "`{login}` approved but pushed the head, so it does not count; push from another account, then approve again: {}",
                    unmet.message
                );
            }
            out.push(unmet);
        } else {
            out.push(finding(
                Severity::Info,
                "needs-person/group-met",
                format!(
                    "{from} needs group `{group}`, met at the head by {}",
                    filled.join(", ")
                ),
            ));
        }
    }
    out
}

#[cfg(test)]
mod tests;
