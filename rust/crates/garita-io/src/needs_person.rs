//! `garita needs-person`: judges the required `garita/needs-person` status of a pull request
//! (RFC-11 §6) and, with `post`, posts it to the head commit. It runs no code from the head: the
//! head's paths and policies are read from git objects in a worktree with nothing checked out,
//! and the target branch comes from the poster's own `target`, never the triggering payload.

use std::cell::{OnceCell, RefCell};
use std::collections::{HashMap, HashSet};
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use garita_core::ObjectId;
use garita_core::config::{CheckForm, Config};
use garita_core::forge::Forge;
use garita_core::forge::github::{PullRequest, Reader};
use garita_core::forge::needs_person::{self, Need, shown};
use garita_core::judge::DECIDER_RULE;
use garita_core::report::{Examined, Report, RunContext, RunError, Severity};
use garita_core::risk::{RiskPolicy, Touched};
use serde_json::Value;

use crate::config_file;
use crate::doctor::{find_program, split_ref};
use crate::engine::risk::{self, Judged};
use crate::engine::scope::Fallback;
use crate::forge::{Gh, github_remote};
use crate::git;
use crate::verdict::{self, Verdict, finding};

const NEEDS_MAX_BYTES: u64 = 8 * 1024 * 1024;

const LIST_TIMEOUT: Duration = Duration::from_secs(60);

/// The fields of a finding's `needs` garita understands; any other, such as a count, may ask
/// for more than one approval from a member meets (RFC-11 open question 1).
const NEED_FIELDS: [&str; 3] = ["group", "logins", "resolved_at"];

/// What `garita needs-person` judges.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Request {
    pub dir: PathBuf,
    pub pr: u64,
    /// The target branch's remote-tracking ref, such as `origin/main`, from the poster's own
    /// configuration.
    pub target: String,
    pub post: bool,
    /// With `post`, post only a failure: a run that may not turn the status to passing.
    pub only_failure: bool,
    /// A report whose findings carry "needs group X", written by the poster's own job.
    pub needs: Option<PathBuf>,
    /// The `PATH` `gh` is looked up in.
    pub path: Option<OsString>,
}

/// The repository a target ref belongs to on GitHub, and the branch it names.
struct Located {
    root: PathBuf,
    tip: ObjectId,
    branch: String,
    owner: String,
    repo: String,
    hostname: Option<String>,
}

/// The single branch ref `target` names, never a bare name git would read as a pushed tag of the
/// same name: the target is a branch, so a tag standing in for it, or an ambiguous name, is refused.
fn branch_ref(root: &Path, target: &str) -> Result<String, RunError> {
    match git::matching_refs(root, target)
        .map_err(|e| RunError::environment(e.to_string()))?
        .as_slice()
    {
        [] => Err(RunError::usage(format!(
            "the target `{target}` names no ref; fetch it first"
        ))),
        [one] if one.starts_with("refs/tags/") => Err(RunError::usage(format!(
            "the target `{target}` names the tag `{one}`, not a branch; name the branch, such as refs/remotes/origin/main"
        ))),
        [one] => Ok(one.clone()),
        many => Err(RunError::usage(format!(
            "the target `{target}` is ambiguous; it names {}. Name the full ref, such as refs/remotes/origin/main",
            many.join(", ")
        ))),
    }
}

fn locate(request: &Request) -> Result<Located, RunError> {
    let root = git::root(&request.dir).map_err(|e| RunError::environment(e.to_string()))?;
    let target = &request.target;
    let full = branch_ref(&root, target)?;
    let tip = match git::resolve_commit(&root, &full) {
        Ok(Some(tip)) => tip,
        Ok(None) => {
            return Err(RunError::usage(format!(
                "the target `{target}` names no commit; fetch it first"
            )));
        }
        Err(e) => return Err(RunError::environment(e.to_string())),
    };
    let (remote, branch) =
        split_ref(&root, &full).map_err(|e| RunError::environment(e.to_string()))?;
    let Some(branch) = branch else {
        return Err(RunError::usage(format!(
            "the target `{target}` names no branch; name it, such as origin/main"
        )));
    };
    let url = git::remote_url(&root, &remote).map_err(|e| RunError::environment(e.to_string()))?;
    let Some((owner, repo, hostname)) = url.as_deref().and_then(github_remote) else {
        return Err(RunError::environment(format!(
            "the remote `{remote}` does not name a GitHub repository"
        )));
    };
    Ok(Located {
        root,
        tip,
        branch,
        owner,
        repo,
        hostname,
    })
}

/// Judges through `gh`, found on the request's `PATH`.
pub fn needs_person(request: &Request) -> Verdict {
    let located = match locate(request) {
        Ok(located) => located,
        Err(error) => return verdict::not_run(error),
    };
    let Some(program) = find_program("gh", &located.root, request.path.as_deref()) else {
        return verdict::not_run(RunError::environment(
            "`gh` is not on PATH, and garita reads the GitHub API through it",
        ));
    };
    let gh = Gh {
        program,
        cwd: located.root.clone(),
        hostname: located.hostname.clone(),
    };
    judge_located(request, &located, &gh)
}

/// Judges through `forge`.
pub fn needs_person_with(request: &Request, forge: &dyn Forge) -> Verdict {
    match locate(request) {
        Ok(located) => judge_located(request, &located, forge),
        Err(error) => verdict::not_run(error),
    }
}

fn judge_located(request: &Request, at: &Located, forge: &dyn Forge) -> Verdict {
    let reader = Reader {
        forge,
        owner: &at.owner,
        repo: &at.repo,
    };
    let pr = match reader.pull_request(request.pr) {
        Ok(pr) => pr,
        Err(e) => {
            return verdict::not_run(RunError::environment(format!(
                "pull request #{} cannot be read, so there is no head to judge or post to: {}",
                request.pr, e.0
            )));
        }
    };
    let mut findings = Vec::new();
    if pr.base_ref != at.branch {
        findings.push(finding(
            Severity::Info,
            "needs-person/base-differs",
            format!(
                "pull request #{} targets `{}`; it is judged against `{}`, the poster's own target, and the status belongs to the head commit",
                pr.number, pr.base_ref, at.branch
            ),
        ));
    }
    let mut needs = from_git(&at.root, &at.tip, &pr);
    let line = OnceCell::new();
    let judged_lists = RefCell::default();
    let content = match &request.needs {
        Some(file) => content_needs(file, &pr.head_sha, &|resolved_at| {
            let read_at = listed_on_target(
                &at.tip,
                resolved_at,
                line.get_or_init(|| {
                    git::first_parents(&at.root, at.tip.as_str()).map_err(|e| e.to_string())
                }),
            )?;
            list_protected(&at.root, at.tip.as_str(), read_at, &judged_lists)
        }),
        None => unjudged(&at.root, &at.tip).map_or(Ok(Vec::new()), Err),
    };
    match content {
        Ok(more) => needs.extend(more),
        Err(why) => needs.push(Need::Unreadable(why)),
    }
    let judged = needs_person::judge(forge, &at.owner, &at.repo, &pr, &needs);
    findings.extend(judged.findings.iter().cloned());
    let counted = |posted| {
        Examined::from([
            (
                "needs".to_string(),
                u64::try_from(needs.len()).unwrap_or(u64::MAX),
            ),
            ("posted".to_string(), posted),
        ])
    };
    if !request.post {
        return verdict::verdict(findings, counted(0), None);
    }
    if request.only_failure && judged.success {
        findings.push(finding(
            Severity::Info,
            "needs-person/success-withheld",
            format!(
                "`success` was judged and not posted to {}: this run may only post a failure, so the status stays as last posted",
                pr.head_sha
            ),
        ));
        return verdict::verdict(findings, counted(0), None);
    }
    match reader.post_status(&pr.head_sha, &judged.fields()) {
        Ok(()) => verdict::verdict(findings, counted(1), None),
        // A failed post leaves whatever status the head had, so the run must not look judged.
        Err(why) => {
            let error = RunError::environment(format!(
                "`{}` was judged and not posted to the head {} of pull request #{}, which keeps the status it had: {why}",
                judged.state(),
                pr.head_sha,
                pr.number
            ));
            let mut report =
                Report::from_run(RunContext::default(), Vec::new(), findings, Some(error));
            report.examined = counted(0);
            Verdict { report }
        }
    }
}

/// The needs the change's git history gives: everything but the content-based ones.
fn from_git(root: &Path, tip: &ObjectId, pr: &PullRequest) -> Vec<Need> {
    let head = match git::resolve_commit(root, &pr.head_sha) {
        Ok(Some(head)) if head.as_str() == pr.head_sha => head,
        Ok(_) => {
            return vec![Need::Unreadable(format!(
                "the head commit {} of pull request #{} is not in this repository; fetch it first",
                pr.head_sha, pr.number
            ))];
        }
        Err(e) => return vec![Need::Unreadable(e.to_string())],
    };
    let worktree = match git::Unchecked::add(root, &head) {
        Ok(w) => w,
        Err(e) => return vec![Need::Unreadable(e.to_string())],
    };
    let judged = risk::judge(&worktree.dir, Some(tip.as_str()), false, Fallback::Remote);
    let mut needs = Vec::new();
    let Some(found) = &judged.risk else {
        return needs;
    };
    if found.class.is_none() {
        let why = judged
            .findings
            .iter()
            .find(|f| f.rule.ends_with("risk-unreadable"))
            .map_or_else(
                || "the class cannot be read".to_string(),
                |f| f.message.clone(),
            );
        needs.push(if judged.no_merge_base {
            Need::NoMergeBase(why)
        } else {
            Need::Unreadable(why)
        });
        return needs;
    }
    if found.needs_person {
        for m in found.matched_by.iter().filter(|m| m.rule.is_some()) {
            let rule = m.rule.as_deref().unwrap_or_default();
            needs.push(Need::Escalation(format!(
                "`{rule}` in `{}` raises the change to class `{}`",
                shown(&m.path),
                m.class
            )));
        }
    }
    match by_path(&worktree.dir, tip, &judged) {
        Ok(more) => needs.extend(more),
        Err(why) => needs.push(Need::Unreadable(why)),
    }
    needs
}

fn needs(policy: &RiskPolicy, touched: &[Touched]) -> bool {
    policy.report(policy.match_change(touched)).needs_person
}

/// Old paths of renamed or deleted files that alone make a policy need a person, and a merge
/// base's policy that needs one where the tip's does not.
fn by_path(head: &Path, tip: &ObjectId, judged: &Judged) -> Result<Vec<Need>, String> {
    let (_, merge_base) = git::tip_and_merge_base(head, tip.as_str()).map_err(|e| e.to_string())?;
    let touched = git::touched_since(head, &merge_base, false).map_err(|e| e.to_string())?;
    let deleted: Vec<String> = git::deleted_since(head, &merge_base)
        .map_err(|e| e.to_string())?
        .into_iter()
        .map(|p| p.to_string_lossy().replace('\\', "/"))
        .collect();
    let present: Vec<Touched> = touched
        .iter()
        .filter(|t| !deleted.contains(&t.path))
        .map(|t| Touched::path(&t.path))
        .collect();
    let old: Vec<&String> = touched
        .iter()
        .filter_map(|t| t.from.as_ref())
        .chain(&deleted)
        .collect();
    let policies: Vec<&RiskPolicy> = [&judged.base, &judged.tip]
        .into_iter()
        .flatten()
        .filter_map(|c: &Config| c.risk.as_ref())
        .collect();
    let mut out = Vec::new();
    for policy in &policies {
        if !needs(policy, &touched) || needs(policy, &present) {
            continue;
        }
        for path in &old {
            let alone = [Touched::path(path)];
            if !needs(policy, &alone) {
                continue;
            }
            let class = policy
                .report(policy.match_change(&alone))
                .class
                .unwrap_or_default();
            let need = Need::OldPath {
                path: (*path).clone(),
                class,
            };
            if !out.contains(&need) {
                out.push(need);
            }
        }
    }
    let stricter = match policies[..] {
        [base, tip] => (needs(base, &touched) && !needs(tip, &touched)).then_some(base),
        _ => None,
    };
    if let Some(base) = stricter {
        let class = base
            .report(base.match_change(&touched))
            .class
            .unwrap_or_default();
        out.push(Need::BaseStricter { class });
    }
    Ok(out)
}

/// Why, with no `--needs` report, the target tip's policy leaves content-based needs unjudged:
/// it declares a native check, the only kind whose findings carry `needs.group`, or it cannot be
/// read. `None` when it can produce no content-based need.
fn unjudged(root: &Path, tip: &ObjectId) -> Option<String> {
    let at = format!("{} at the target tip {}", config_file::PATH, tip.as_str());
    let text = match git::show_file(root, tip.as_str(), config_file::PATH) {
        Ok(Some(text)) => text,
        Ok(None) => return None,
        Err(e) => return Some(format!("could not read {at}: {e}")),
    };
    let config = match Config::parse(&text) {
        Ok(config) => config,
        Err(e) => return Some(format!("{at} is not a valid config: {e}")),
    };
    let native: Vec<String> = config
        .checks
        .iter()
        .filter(|c| matches!(c.form, CheckForm::Native { .. }))
        .map(|c| format!("`{}`", c.name))
        .collect();
    (!native.is_empty()).then(|| {
        format!(
            "{at} declares the native check {}, whose findings may carry needs.group, and no \
             report was given, so content-based needs were not judged; write one at the head in \
             the poster's own job with tools the target branch installs, and pass it as --needs <file>",
            native.join(", ")
        )
    })
}

/// The "needs group X" findings of a report the poster's job wrote at `head`; a report that did
/// not run, cannot be read or names another commit is an error, never an empty list.
fn content_needs(
    file: &Path,
    head: &str,
    on_target: &dyn Fn(&Value) -> Result<(), String>,
) -> Result<Vec<Need>, String> {
    let report_file = file.display();
    let size = std::fs::metadata(file)
        .map_err(|e| format!("the needs report {report_file} cannot be read: {e}"))?
        .len();
    if size > NEEDS_MAX_BYTES {
        return Err(format!(
            "the needs report {report_file} is over {NEEDS_MAX_BYTES} bytes"
        ));
    }
    let text = std::fs::read_to_string(file)
        .map_err(|e| format!("the needs report {report_file} cannot be read: {e}"))?;
    let report: Value = serde_json::from_str(&text)
        .map_err(|e| format!("the needs report {report_file} is not JSON: {e}"))?;
    let status = report["status"].as_str().unwrap_or_default();
    // The status is the tool's own word (RFC-13 §5); garita takes only `not-run` (and a missing or
    // errored status) as "did not complete", never enforcing a vocabulary on it.
    if status.is_empty() || status == "not-run" || !report["error"].is_null() {
        return Err(format!(
            "the needs report {report_file} has status `{}`, so its findings may be missing",
            shown(status)
        ));
    }
    match report["commit"].as_str() {
        Some(commit) if commit == head => {}
        Some(commit) => {
            return Err(format!(
                "the needs report {report_file} is of commit {}, not the head {head}",
                shown(commit)
            ));
        }
        None => {
            return Err(format!(
                "the needs report {report_file} names no commit, so it may not be of the head {head}"
            ));
        }
    }
    let findings = report["findings"]
        .as_array()
        .ok_or_else(|| format!("the needs report {report_file} has no findings list"))?;
    let mut out = Vec::new();
    for f in findings {
        let Some(needs) = f.get("needs").filter(|n| !n.is_null()) else {
            if let Some(need) = need_without_group(f, &report_file)? {
                out.push(need);
            }
            continue;
        };
        let group = needs["group"]
            .as_str()
            .filter(|g| !g.is_empty())
            .ok_or_else(|| format!("the needs report {report_file} has a need with no group"))?;
        let rule = f["rule"].as_str().unwrap_or("?");
        let place = f["file"]
            .as_str()
            .map_or_else(String::new, |p| format!(" in `{}`", shown(p)));
        let from = format!("`{}`{place}", shown(rule));
        let group = shown(group);
        let mut unknown: Vec<String> = needs
            .as_object()
            .into_iter()
            .flat_map(|o| o.keys())
            .filter(|k| !NEED_FIELDS.contains(&k.as_str()))
            .map(|k| shown(k))
            .collect();
        let logins = logins(&needs["logins"]).unwrap_or_else(|| {
            unknown.push("logins".to_string());
            Vec::new()
        });
        if !logins.is_empty() {
            on_target(&needs["resolved_at"]).map_err(|why| {
                format!("{why} (who may meet group `{group}`, in the needs report {report_file})")
            })?;
        }
        out.push(if unknown.is_empty() {
            Need::Group {
                group,
                from,
                logins,
            }
        } else {
            Need::GroupUnsupported {
                group,
                from,
                fields: unknown,
            }
        });
    }
    Ok(out)
}

/// The need a finding with no `needs` object implies: `Err` for a decider finding that names no
/// group, since approvals could never meet it; an unreadable need for a record urzua could not
/// read, so that what it decides is unknown; `None` for any other finding, which is urzua's own
/// check's to fail.
fn need_without_group(f: &Value, shown_at: &dyn std::fmt::Display) -> Result<Option<Need>, String> {
    let rule = f["rule"].as_str().unwrap_or_default();
    if rule.rsplit('/').next() == Some(DECIDER_RULE) {
        return Err(format!(
            "the needs report {shown_at} has a `{}` finding that names no group, so there is no \
             group whose approvals could meet it",
            shown(rule)
        ));
    }
    if !unreadable_record(rule, f) {
        return Ok(None);
    }
    let place = f["file"]
        .as_str()
        .map_or_else(String::new, |p| format!(" `{}`", shown(p)));
    let message = f["message"].as_str().unwrap_or("no reason given");
    Ok(Some(Need::Unreadable(format!(
        "the record{place} could not be read (`{}`): {}",
        shown(rule),
        shown(message)
    ))))
}

/// Whether a finding says urzua could not read a record: a link in a record's place, or a header
/// it could not parse. `header.required-fields` also reports one absent field, and then suggests
/// the edit that adds it; without that suggestion no field was read. urzua doesn't promise that
/// difference. Once it reports an unreadable record under `diff.decider-required`, with its group,
/// this function has nothing left to do.
fn unreadable_record(rule: &str, f: &Value) -> bool {
    match rule.rsplit('/').next() {
        Some("identity.record-symlink-escapes") => true,
        Some("header.required-fields") => f["suggested_action"].is_null(),
        _ => false,
    }
}

/// The logins a need lists: none when it has no list, `None` when it is not a list of names.
fn logins(listed: &Value) -> Option<Vec<String>> {
    match listed {
        Value::Null => Some(Vec::new()),
        Value::Array(logins) => logins
            .iter()
            .map(|l| {
                l.as_str()
                    .filter(|l| !l.trim().is_empty())
                    .map(str::to_string)
            })
            .collect(),
        _ => None,
    }
}

/// The file urzua reads its groups' logins from.
const LIST_FILE: &str = ".urzua/config.yaml";

/// Why the logins in [`LIST_FILE`] at `commit` don't count: a change to that file, or to garita's
/// own policy, needs no person there. `None` when both need one.
fn list_unprotected(root: &Path, commit: &str) -> Option<String> {
    let read = || -> Result<Option<String>, String> {
        let id = git::resolve_commit(root, commit)
            .map_err(|e| e.to_string())?
            .ok_or_else(|| format!("{commit} is not a commit here"))?;
        let found = git::Objects::new(root)
            .file(&id, LIST_FILE, Instant::now() + LIST_TIMEOUT)
            .map_err(|e| format!("`{LIST_FILE}` cannot be read: {e}"))?;
        if found.is_none() {
            return Err(format!("there is no `{LIST_FILE}`"));
        }
        let text = git::show_file(root, id.as_str(), config_file::PATH)
            .map_err(|e| e.to_string())?
            .ok_or_else(|| format!("there is no `{}`", config_file::PATH))?;
        let config = Config::parse(&text)
            .map_err(|e| format!("`{}` is not valid: {e}", config_file::PATH))?;
        Ok([LIST_FILE, config_file::PATH]
            .into_iter()
            .find(|path| {
                !config
                    .risk
                    .as_ref()
                    .is_some_and(|policy| needs(policy, &[Touched::path(path)]))
            })
            .map(|path| format!("a change to `{path}` needs no person")))
    };
    read().unwrap_or_else(Some)
}

/// Refuses a list of logins that is not protected at the target `tip`, or was not at `read_at`.
/// Each commit is judged once.
fn list_protected(
    root: &Path,
    tip: &str,
    read_at: &str,
    judged: &RefCell<HashMap<String, Option<String>>>,
) -> Result<(), String> {
    let why = |commit: &str| {
        let mut judged = judged.borrow_mut();
        judged
            .entry(commit.to_ascii_lowercase())
            .or_insert_with(|| list_unprotected(root, commit))
            .clone()
    };
    if let Some(why) = why(tip) {
        return Err(format!(
            "the list is not protected: {why} at the target tip {tip}; add `{LIST_FILE}` to risk.protected there"
        ));
    }
    if let Some(why) = why(read_at) {
        return Err(format!(
            "this branch is older than the list's protection, so update it from the target branch: {why} at {read_at}"
        ));
    }
    Ok(())
}

/// The commit a list of logins was read from, when it is on `line`, the target branch's own commits.
/// One that came in on a merged branch is not enough: a list put in and taken out there was never
/// the target's.
fn listed_on_target<'a>(
    tip: &ObjectId,
    resolved_at: &'a Value,
    line: &Result<HashSet<String>, String>,
) -> Result<&'a str, String> {
    let at = resolved_at
        .as_str()
        .filter(|c| c.len() == tip.as_str().len() && c.bytes().all(|b| b.is_ascii_hexdigit()))
        .ok_or("the list names no commit it was read from")?;
    match line {
        Ok(line) if line.contains(&at.to_ascii_lowercase()) => Ok(at),
        Ok(_) => Err(format!(
            "the list was read at {at}, which is not one of the target branch's own commits"
        )),
        Err(e) => Err(format!(
            "whether {at} is one of the target branch's own commits cannot be read: {e}"
        )),
    }
}
