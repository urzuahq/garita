//! What the GitHub API says applies to a branch: its rulesets, branch protection, CODEOWNERS
//! and the repository settings RFC-11 §3 reads.

use serde_json::Value;

use super::codeowners::{self, Codeowners};
use super::{Forge, Reply};

const PER_PAGE: usize = 100;
const MAX_PAGES: usize = 10;

/// A source that could not be read, named for the finding.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Unreadable(pub String);

pub type Read<T> = Result<T, Unreadable>;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Actor {
    pub kind: String,
    pub id: Option<u64>,
}

impl Actor {
    /// An organization admin, or the repository's `admin` role (role id 5).
    pub fn admin(&self) -> bool {
        self.kind == "OrganizationAdmin" || (self.kind == "RepositoryRole" && self.id == Some(5))
    }

    pub fn shown(&self) -> String {
        match self.id {
            Some(id) if self.kind != "OrganizationAdmin" => format!("{} {id}", self.kind),
            _ => self.kind.clone(),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Ruleset {
    pub id: u64,
    pub name: String,
    pub enforcement: String,
    pub bypass: Vec<Actor>,
    pub rules: Vec<(String, Value)>,
    /// Whether it targets repositories by a custom property.
    pub by_property: bool,
}

impl Ruleset {
    pub fn active(&self) -> bool {
        self.enforcement == "active"
    }

    pub fn shown(&self) -> String {
        format!("ruleset `{}` ({})", self.name, self.id)
    }

    pub fn rule(&self, kind: &str) -> Option<&Value> {
        self.rules.iter().find(|(k, _)| k == kind).map(|(_, v)| v)
    }

    /// The status contexts its `required_status_checks` rule requires, with their App.
    pub fn checks(&self) -> Vec<(String, Option<u64>)> {
        self.rule("required_status_checks")
            .and_then(|p| p["required_status_checks"].as_array())
            .into_iter()
            .flatten()
            .filter_map(|c| {
                let context = c["context"].as_str()?.to_string();
                Some((context, c["integration_id"].as_u64()))
            })
            .collect()
    }
}

/// Classic branch protection, as `GET .../branches/{branch}/protection` gives it.
#[derive(Debug, Clone, PartialEq)]
pub struct Classic {
    pub reviews: Option<Value>,
    pub checks: Vec<(String, Option<u64>)>,
    pub strict: bool,
    pub enforce_admins: bool,
    pub allow_force_pushes: bool,
    pub allow_deletions: bool,
}

impl Classic {
    fn review(&self, key: &str) -> bool {
        self.reviews
            .as_ref()
            .is_some_and(|r| r[key].as_bool() == Some(true))
    }

    pub fn requires_pr(&self) -> bool {
        self.reviews.is_some()
    }

    pub fn review_count(&self) -> u64 {
        self.reviews
            .as_ref()
            .and_then(|r| r["required_approving_review_count"].as_u64())
            .unwrap_or(0)
    }

    pub fn code_owners(&self) -> bool {
        self.review("require_code_owner_reviews")
    }

    pub fn dismisses_stale(&self) -> bool {
        self.review("dismiss_stale_reviews")
    }

    pub fn last_push(&self) -> bool {
        self.review("require_last_push_approval")
    }

    /// Who `bypass_pull_request_allowances` names, as `users`, `teams` and `apps`.
    pub fn allowances(&self) -> Vec<String> {
        let Some(reviews) = &self.reviews else {
            return Vec::new();
        };
        let mut out = Vec::new();
        for (key, name) in [("users", "login"), ("teams", "slug"), ("apps", "slug")] {
            for who in reviews["bypass_pull_request_allowances"][key]
                .as_array()
                .into_iter()
                .flatten()
            {
                out.push(format!("{key}: {}", who[name].as_str().unwrap_or("?")));
            }
        }
        out
    }
}

/// The repository's own facts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Repository {
    pub default_branch: String,
    pub organization: bool,
}

/// The CODEOWNERS file the forge uses for a branch.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActiveFile {
    pub location: &'static str,
    pub bytes: usize,
    pub file: Codeowners,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Installation {
    pub app_id: u64,
    pub slug: String,
    pub permissions: Vec<(String, String)>,
}

/// A GitHub account, as a pull request or a review names it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Account {
    pub id: u64,
    pub login: String,
    /// Whether GitHub types it `Bot`.
    pub bot: bool,
}

impl Account {
    /// `None` when its id, login or type cannot be read.
    fn read(v: &Value) -> Option<Self> {
        Some(Self {
            id: v["id"].as_u64()?,
            login: v["login"].as_str()?.to_string(),
            bot: v["type"].as_str()? == "Bot",
        })
    }
}

/// A pull request, as `GET .../pulls/{number}` gives it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PullRequest {
    pub number: u64,
    pub head_sha: String,
    pub head_ref: String,
    /// Whether the head branch is in this repository rather than a fork.
    pub head_here: bool,
    pub base_ref: String,
    pub author: Account,
}

/// One review; `user` is `None` when the account cannot be read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Review {
    pub user: Option<Account>,
    pub state: String,
    pub commit_id: Option<String>,
}

pub struct Reader<'a> {
    pub forge: &'a dyn Forge,
    pub owner: &'a str,
    pub repo: &'a str,
}

fn enc(segment: &str) -> String {
    let mut out = String::new();
    for b in segment.bytes() {
        if b.is_ascii_alphanumeric() || b"-._~".contains(&b) {
            out.push(char::from(b));
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

impl Reader<'_> {
    fn base(&self) -> String {
        format!("/repos/{}/{}", enc(self.owner), enc(self.repo))
    }

    fn json(&self, path: &str) -> Read<Option<Value>> {
        match self.forge.get(path) {
            Reply::Answered { status: 200, body } => {
                serde_json::from_str(&body).map(Some).map_err(|e| {
                    Unreadable(format!("GET {path} answered JSON garita cannot read: {e}"))
                })
            }
            Reply::Answered { status: 404, .. } => Ok(None),
            Reply::Answered { status, .. } => {
                Err(Unreadable(format!("GET {path} answered HTTP {status}")))
            }
            Reply::Failed(why) => Err(Unreadable(format!("GET {path} failed: {why}"))),
        }
    }

    fn found(&self, path: &str) -> Read<Value> {
        self.json(path)?
            .ok_or_else(|| Unreadable(format!("GET {path} answered HTTP 404")))
    }

    fn pages(&self, path: &str) -> Read<Vec<Value>> {
        let sep = if path.contains('?') { '&' } else { '?' };
        let mut out = Vec::new();
        for page in 1..=MAX_PAGES {
            let at = format!("{path}{sep}per_page={PER_PAGE}&page={page}");
            let items = self.found(&at)?;
            let items = items
                .as_array()
                .ok_or_else(|| Unreadable(format!("GET {at} answered no list")))?;
            out.extend(items.iter().cloned());
            if items.len() < PER_PAGE {
                return Ok(out);
            }
        }
        Err(Unreadable(format!(
            "GET {path} has more than {} entries",
            PER_PAGE * MAX_PAGES
        )))
    }

    pub fn repository(&self) -> Read<Repository> {
        let path = self.base();
        let repo = self.found(&path)?;
        let default_branch = repo["default_branch"]
            .as_str()
            .ok_or_else(|| Unreadable(format!("GET {path} gave no default_branch")))?
            .to_string();
        Ok(Repository {
            default_branch,
            organization: repo["owner"]["type"].as_str() == Some("Organization"),
        })
    }

    /// The rules that apply to `branch`, each with the ruleset it comes from, whose
    /// enforcement and bypass actors are read in full.
    pub fn applied(&self, branch: &str) -> Read<Vec<(String, Ruleset)>> {
        let path = format!("{}/rules/branches/{}", self.base(), enc(branch));
        let mut rulesets: Vec<Ruleset> = Vec::new();
        let mut out = Vec::new();
        for rule in self.pages(&path)? {
            let kind = rule["type"]
                .as_str()
                .ok_or_else(|| Unreadable(format!("GET {path} gave a rule with no type")))?;
            let id = rule["ruleset_id"]
                .as_u64()
                .ok_or_else(|| Unreadable(format!("GET {path} gave a rule with no ruleset_id")))?;
            let ruleset = match rulesets.iter().find(|r| r.id == id) {
                Some(r) => r.clone(),
                None => {
                    let source = rule["ruleset_source"].as_str().unwrap_or_default();
                    let r = self.ruleset(id, rule["ruleset_source_type"].as_str(), source)?;
                    rulesets.push(r.clone());
                    r
                }
            };
            out.push((kind.to_string(), ruleset));
        }
        Ok(out)
    }

    fn ruleset(&self, id: u64, source_type: Option<&str>, source: &str) -> Read<Ruleset> {
        let path = match source_type {
            Some("Repository") => format!("{}/rulesets/{id}", self.base()),
            Some("Organization") => format!("/orgs/{}/rulesets/{id}", enc(source)),
            other => {
                return Err(Unreadable(format!(
                    "ruleset {id} has the source type {}, which is neither Repository nor Organization",
                    other.unwrap_or("(none)")
                )));
            }
        };
        let r = self.found(&path)?;
        let (Some(enforcement), Some(bypass)) =
            (r["enforcement"].as_str(), r["bypass_actors"].as_array())
        else {
            return Err(Unreadable(format!(
                "GET {path} gave no enforcement or bypass_actors, which the API leaves out for a token without admin access"
            )));
        };
        let rules = r["rules"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|rule| {
                let kind = rule["type"].as_str()?.to_string();
                Some((kind, rule["parameters"].clone()))
            })
            .collect();
        Ok(Ruleset {
            id,
            name: r["name"].as_str().unwrap_or("?").to_string(),
            enforcement: enforcement.to_string(),
            bypass: bypass
                .iter()
                .map(|a| Actor {
                    kind: a["actor_type"].as_str().unwrap_or("?").to_string(),
                    id: a["actor_id"].as_u64(),
                })
                .collect(),
            rules,
            by_property: !r["conditions"]["repository_property"].is_null(),
        })
    }

    /// Rulesets that are not `active` and target `branch`, read in full.
    pub fn inactive(&self, branch: &str, default_branch: &str) -> Read<Vec<Ruleset>> {
        let path = format!("{}/rulesets?includes_parents=true", self.base());
        let mut out = Vec::new();
        for summary in self.pages(&path)? {
            if summary["enforcement"].as_str() == Some("active") {
                continue;
            }
            let id = summary["id"]
                .as_u64()
                .ok_or_else(|| Unreadable(format!("GET {path} gave a ruleset with no id")))?;
            let source = summary["source"].as_str().unwrap_or_default();
            let full = self.ruleset_value(id, summary["source_type"].as_str(), source)?;
            if targets(&full["conditions"]["ref_name"], branch, default_branch) {
                let source_type = summary["source_type"].as_str();
                out.push(self.ruleset(id, source_type, source)?);
            }
        }
        Ok(out)
    }

    fn ruleset_value(&self, id: u64, source_type: Option<&str>, source: &str) -> Read<Value> {
        let path = match source_type {
            Some("Organization") => format!("/orgs/{}/rulesets/{id}", enc(source)),
            _ => format!("{}/rulesets/{id}", self.base()),
        };
        self.found(&path)
    }

    /// Branch protection, `None` when the branch has none.
    pub fn classic(&self, branch: &str, has_rules: bool) -> Read<Option<Classic>> {
        let path = format!("{}/branches/{}", self.base(), enc(branch));
        let protected = self.found(&path)?["protected"].as_bool() == Some(true);
        if !protected {
            return Ok(None);
        }
        let at = format!("{path}/protection");
        let Some(p) = self.json(&at)? else {
            if has_rules {
                return Ok(None);
            }
            return Err(Unreadable(format!(
                "GET {at} answered HTTP 404, yet the branch is protected and no ruleset applies to it"
            )));
        };
        let checks = p["required_status_checks"]["checks"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|c| Some((c["context"].as_str()?.to_string(), c["app_id"].as_u64())))
            .collect();
        let on = |key: &str| p[key]["enabled"].as_bool() == Some(true);
        Ok(Some(Classic {
            reviews: p.get("required_pull_request_reviews").cloned(),
            checks,
            strict: p["required_status_checks"]["strict"].as_bool() == Some(true),
            enforce_admins: on("enforce_admins"),
            allow_force_pushes: on("allow_force_pushes"),
            allow_deletions: on("allow_deletions"),
        }))
    }

    /// Every file path at the branch's tip.
    pub fn tree(&self, branch: &str) -> Read<Vec<String>> {
        let path = format!("{}/git/trees/{}?recursive=1", self.base(), enc(branch));
        let v = self.found(&path)?;
        if v["truncated"].as_bool() != Some(false) {
            return Err(Unreadable(format!("GET {path} gave a truncated tree")));
        }
        Ok(v["tree"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|e| e["type"].as_str() == Some("blob"))
            .filter_map(|e| e["path"].as_str().map(str::to_string))
            .collect())
    }

    pub fn actions_can_approve(&self) -> Read<bool> {
        let path = format!("{}/actions/permissions/workflow", self.base());
        let v = self.found(&path)?;
        v["can_approve_pull_request_reviews"]
            .as_bool()
            .ok_or_else(|| {
                Unreadable(format!(
                    "GET {path} gave no can_approve_pull_request_reviews"
                ))
            })
    }

    pub fn installations(&self) -> Read<Vec<Installation>> {
        let path = format!("/orgs/{}/installations", enc(self.owner));
        let v = self.found(&format!("{path}?per_page={PER_PAGE}"))?;
        let list = v["installations"]
            .as_array()
            .ok_or_else(|| Unreadable(format!("GET {path} gave no installations")))?;
        if v["total_count"].as_u64().unwrap_or(0) > PER_PAGE as u64 {
            return Err(Unreadable(format!(
                "GET {path} lists more than {PER_PAGE} installations"
            )));
        }
        Ok(list
            .iter()
            .map(|i| Installation {
                app_id: i["app_id"].as_u64().unwrap_or(0),
                slug: i["app_slug"].as_str().unwrap_or("?").to_string(),
                permissions: i["permissions"]
                    .as_object()
                    .into_iter()
                    .flatten()
                    .map(|(k, v)| (k.clone(), v.as_str().unwrap_or_default().to_string()))
                    .collect(),
            })
            .collect())
    }

    /// The CODEOWNERS file the forge uses on `branch`, `None` when there is none, with the
    /// lines its errors endpoint reports treated as ignored.
    pub fn codeowners(&self, branch: &str) -> Read<Option<ActiveFile>> {
        for location in codeowners::LOCATIONS {
            let path = format!("{}/contents/{location}?ref={}", self.base(), enc(branch));
            let text = match self.forge.get_raw(&path) {
                Reply::Answered { status: 200, body } => body,
                Reply::Answered { status: 404, .. } => continue,
                Reply::Answered { status, .. } => {
                    return Err(Unreadable(format!("GET {path} answered HTTP {status}")));
                }
                Reply::Failed(why) => return Err(Unreadable(format!("GET {path} failed: {why}"))),
            };
            let errors = self.codeowners_errors(branch)?;
            let errors: Vec<(u64, String)> = errors
                .into_iter()
                .filter(|(at, _, _)| at == location)
                .map(|(_, line, why)| (line, why))
                .collect();
            return Ok(Some(ActiveFile {
                location,
                bytes: text.len(),
                file: Codeowners::parse(&text, &errors),
            }));
        }
        Ok(None)
    }

    fn codeowners_errors(&self, branch: &str) -> Read<Vec<(String, u64, String)>> {
        let path = format!("{}/codeowners/errors?ref={}", self.base(), enc(branch));
        let v = self.found(&path)?;
        Ok(v["errors"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|e| {
                Some((
                    e["path"].as_str()?.to_string(),
                    e["line"].as_u64()?,
                    e["kind"].as_str().unwrap_or("error").to_string(),
                ))
            })
            .collect())
    }
}

impl Reader<'_> {
    pub fn pull_request(&self, number: u64) -> Read<PullRequest> {
        let path = format!("{}/pulls/{number}", self.base());
        let v = self.found(&path)?;
        let bad = |what: &str| Unreadable(format!("GET {path} gave no readable {what}"));
        let head_sha = v["head"]["sha"]
            .as_str()
            .filter(|s| s.len() >= 40 && s.bytes().all(|b| b.is_ascii_hexdigit()))
            .ok_or_else(|| bad("head sha"))?;
        let head_ref = v["head"]["ref"].as_str().ok_or_else(|| bad("head ref"))?;
        let base_ref = v["base"]["ref"].as_str().ok_or_else(|| bad("base ref"))?;
        let author = Account::read(&v["user"]).ok_or_else(|| bad("author"))?;
        let here = format!("{}/{}", self.owner, self.repo);
        let head_here = v["head"]["repo"]["full_name"]
            .as_str()
            .is_some_and(|f| f.eq_ignore_ascii_case(&here));
        Ok(PullRequest {
            number,
            head_sha: head_sha.to_ascii_lowercase(),
            head_ref: head_ref.to_string(),
            head_here,
            base_ref: base_ref.to_string(),
            author,
        })
    }

    /// Every review of the pull request, oldest first, as GitHub lists them.
    pub fn reviews(&self, number: u64) -> Read<Vec<Review>> {
        let path = format!("{}/pulls/{number}/reviews", self.base());
        Ok(self
            .pages(&path)?
            .iter()
            .map(|r| Review {
                user: Account::read(&r["user"]),
                state: r["state"].as_str().unwrap_or_default().to_string(),
                commit_id: r["commit_id"].as_str().map(str::to_ascii_lowercase),
            })
            .collect())
    }

    /// The ids of the members of the team `slug` in `org`, child teams' members included.
    pub fn team_members(&self, org: &str, slug: &str) -> Read<Vec<u64>> {
        let path = format!("/orgs/{}/teams/{}/members", enc(org), enc(slug));
        self.pages(&path)?
            .iter()
            .map(|m| {
                m["id"]
                    .as_u64()
                    .ok_or_else(|| Unreadable(format!("GET {path} gave a member with no id")))
            })
            .collect()
    }

    /// Who pushed the pull request's head commit to its branch, from the repository's activity.
    pub fn pusher(&self, pr: &PullRequest) -> Read<Account> {
        if !pr.head_here {
            return Err(Unreadable(format!(
                "the head branch of pull request #{} is in a fork, so who pushed its head cannot be read",
                pr.number
            )));
        }
        let path = format!(
            "{}/activity?ref={}&per_page={PER_PAGE}",
            self.base(),
            enc(&format!("refs/heads/{}", pr.head_ref))
        );
        let v = self.found(&path)?;
        let list = v
            .as_array()
            .ok_or_else(|| Unreadable(format!("GET {path} answered no list")))?;
        let push = list
            .iter()
            .find(|a| {
                a["after"]
                    .as_str()
                    .is_some_and(|s| s.eq_ignore_ascii_case(&pr.head_sha))
            })
            .ok_or_else(|| {
                Unreadable(format!(
                    "GET {path} lists no push of the head {} among its latest {PER_PAGE} activities",
                    pr.head_sha
                ))
            })?;
        Account::read(&push["actor"])
            .ok_or_else(|| Unreadable(format!("GET {path} gave the head's push no readable actor")))
    }

    /// Posts a commit status; `Err` says why it was not posted.
    pub fn post_status(&self, sha: &str, fields: &[(&str, &str)]) -> Result<(), String> {
        let path = format!("{}/statuses/{}", self.base(), enc(sha));
        match self.forge.post(&path, fields) {
            Reply::Answered { status: 201, .. } => Ok(()),
            Reply::Answered { status, .. } => Err(format!("POST {path} answered HTTP {status}")),
            Reply::Failed(why) => Err(format!("POST {path} failed: {why}")),
        }
    }

    /// The environment `name`'s deployment-branch policy: `None` when there is no such environment.
    pub fn environment(&self, name: &str) -> Read<Option<(Value, Vec<Value>)>> {
        let path = format!("{}/environments/{}", self.base(), enc(name));
        let Some(env) = self.json(&path)? else {
            return Ok(None);
        };
        let policies =
            if env["deployment_branch_policy"]["custom_branch_policies"].as_bool() == Some(true) {
                let at = format!("{path}/deployment-branch-policies?per_page={PER_PAGE}");
                let v = self.found(&at)?;
                let list = v["branch_policies"]
                    .as_array()
                    .ok_or_else(|| Unreadable(format!("GET {at} gave no branch_policies")))?;
                if v["total_count"].as_u64() != Some(list.len() as u64) {
                    return Err(Unreadable(format!(
                        "GET {at} lists more branch policies than one page holds"
                    )));
                }
                list.clone()
            } else {
                Vec::new()
            };
        Ok(Some((env["deployment_branch_policy"].clone(), policies)))
    }
}

/// Whether a ruleset's `ref_name` condition takes `branch`.
fn targets(condition: &Value, branch: &str, default_branch: &str) -> bool {
    let full = format!("refs/heads/{branch}");
    let hit = |key: &str| {
        condition[key].as_array().into_iter().flatten().any(|p| {
            match p.as_str().unwrap_or_default() {
                "~ALL" => true,
                "~DEFAULT_BRANCH" => branch == default_branch,
                pattern => codeowners::glob_matches(pattern, &full),
            }
        })
    };
    condition.is_null() || (hit("include") && !hit("exclude"))
}
