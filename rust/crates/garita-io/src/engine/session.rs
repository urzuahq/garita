use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Instant, SystemTime};

use garita_core::ObjectId;
use garita_core::argv::Placeholder;
use garita_core::config::{Builtin, Check, CheckForm, Config, OnExceed, StageBudget, satisfies};
use garita_core::receipt::file_name;
use garita_core::report::{
    CheckEntry, CheckKind, CheckStatus, Finding, MetBy, NextAction, Report, RequiredCheck, Risk,
    RunContext, RunError, RunStatus, Severity, StageEntry, Trigger, rerun_argv,
};

use super::builtin;
use super::checks::{self, Checks, Owned};
use super::exec;
use super::finding::{finding, run_finding, seconds};
use super::judge::{self, CheckResult, Record};
use super::native::{self, Describes};
use super::plan::{self, Planned};
use super::record::{self, RunFacts};
use super::regenerate;
use super::risk;
use super::scope::{self, Resolved};
use super::select::{self, Pick};
use super::stages::{self, Stop};
use super::{Clock, Outcome, Request};
use crate::config_file::{self, Loaded};
use crate::git;
use crate::receipts::{self, Listing};

pub fn run(request: &Request, clock: &dyn Clock) -> Outcome {
    let trigger = request.trigger;
    let root = match git::root(&request.dir) {
        Ok(root) => root,
        Err(e) => return Outcome::not_run(trigger, None, RunError::environment(e.to_string())),
    };
    let tree = tree_of(&root, trigger).ok();
    let actors = match request.actors.as_deref().filter(|_| request.base.is_some()) {
        None => None,
        Some(given) => match native::actors_file(&request.dir, &root, given) {
            Ok(actors) => Some(actors),
            Err(e) => return Outcome::not_run(trigger, tree.map(|t| t.as_str().to_string()), e),
        },
    };
    let loaded = match config_file::load(&root) {
        Ok(loaded) => loaded,
        Err(e) => {
            let tree = tree.map(|t| t.as_str().to_string());
            return Outcome::not_run(trigger, tree, RunError::config(e.to_string()));
        }
    };
    let shown = tree.as_ref().map(|t| t.as_str().to_string());
    match Session::start(root, request, clock, loaded, tree) {
        Ok(mut session) => {
            session.actors = actors;
            session.run()
        }
        Err(e) => Outcome::not_run(trigger, shown, RunError::environment(e)),
    }
}

/// The index's tree at the commit trigger, where no commit exists yet; else HEAD's tree.
fn tree_of(root: &Path, trigger: Trigger) -> Result<ObjectId, String> {
    let head = git::head_commit(root).map_err(|e| e.to_string())?;
    match (trigger, head) {
        (Trigger::Commit, _) | (_, None) => git::tree_of_index(root),
        (_, Some(commit)) => git::tree_of_commit(root, commit.as_str()),
    }
    .map_err(|e| e.to_string())
}

struct Session<'a> {
    root: PathBuf,
    request: &'a Request,
    clock: &'a dyn Clock,
    loaded: Loaded,
    run_id: String,
    started: SystemTime,
    timer: Instant,
    commit: Option<ObjectId>,
    tree: ObjectId,
    worktree: ObjectId,
    dirty: bool,
    /// The report's `risk`, judged as the run starts.
    risk: Option<Risk>,
    risk_findings: Vec<Finding>,
    /// The merge base's config, whose definitions the checks only it requires use.
    base: Option<Config>,
    /// The base ref's tip's config, when it differs from the merge base's; the checks it requires
    /// and the run's trigger settings use it.
    tip: Option<Config>,
    /// Every path the class was matched on; a counted no-input skip selects none of them.
    touched: Vec<String>,
    /// No check is required: no merge base, and no `risk` in the change's config.
    requires_none: bool,
    /// `core.autocrlf` read before any check ran, which `clean-tree` honours.
    autocrlf: Result<Option<String>, String>,
    /// Each native tool's `describe`, read once per run (RFC-2 §6).
    describes: Describes,
    /// The validated `--actors` path on a base-ref run, and whether a unit carrying it ran.
    actors: Option<String>,
    actors_forwarded: AtomicBool,
}

impl<'a> Session<'a> {
    fn start(
        root: PathBuf,
        request: &'a Request,
        clock: &'a dyn Clock,
        loaded: Loaded,
        tree: Option<ObjectId>,
    ) -> Result<Self, String> {
        let started = clock.now();
        let timer = Instant::now();
        let commit = match request.trigger {
            Trigger::Commit => None,
            _ => git::head_commit(&root).map_err(|e| e.to_string())?,
        };
        let tree = match tree {
            Some(tree) => tree,
            None => tree_of(&root, request.trigger)?,
        };
        let worktree = git::worktree_tree(&root).map_err(|e| e.to_string())?;
        let autocrlf = git::autocrlf(&root).map_err(|e| e.to_string());
        Ok(Self {
            autocrlf,
            dirty: worktree != tree,
            root,
            request,
            clock,
            loaded,
            run_id: crate::clock::run_id(),
            started,
            timer,
            commit,
            tree,
            worktree,
            risk: None,
            risk_findings: Vec::new(),
            base: None,
            tip: None,
            touched: Vec::new(),
            requires_none: false,
            describes: Describes::default(),
            actors: None,
            actors_forwarded: AtomicBool::new(false),
        })
    }

    fn run(mut self) -> Outcome {
        let requires = requires_error(&self.loaded.config, &self.request.version);
        if let Some(error) = requires
            .is_none()
            .then(|| self.remote_base_missing())
            .flatten()
        {
            return self.finish(None, Ran::default(), Some(error));
        }
        let judged = risk::judge(
            &self.root,
            self.request.base.as_deref(),
            self.request.trigger == Trigger::Commit,
            scope::Fallback::at(self.request.trigger),
        );
        self.requires_none = judged.requires_none(&self.loaded.config);
        self.risk = judged.risk;
        self.risk_findings.extend(judged.findings);
        self.base = judged.base;
        self.tip = judged.tip;
        self.touched = judged.touched;
        let measured = judged.measured;
        if let Some(error) = requires {
            return self.finish(None, Ran::default(), Some(RunError::config(error)));
        }
        let resolved = scope::resolve(&self.root, self.policy(), self.request, measured);
        let mut scope = match resolved {
            Ok(scope) => scope,
            Err(error) => return self.finish(None, Ran::default(), Some(error)),
        };
        let history = receipts::list(&self.root).unwrap_or_else(|e| {
            let message = format!("could not read past receipts, so nothing is demoted: {e}");
            scope
                .findings
                .push(run_finding(Severity::Info, "receipts-unreadable", message));
            Listing::default()
        });
        let checks = self.checks();
        let (picks, ignored) = select::select(
            &checks,
            self.request.trigger,
            &self.request.checks,
            &history,
            &mut |stored| receipts::vouch(&self.root, stored),
        );
        scope.findings.extend(ignored);
        if picks.is_empty() && self.request.checks.is_empty() {
            let message = format!(
                "no check is configured for the `{}` trigger",
                self.request.trigger.as_str()
            );
            scope
                .findings
                .push(run_finding(Severity::Warning, "no-checks", message));
        }
        let unknown = unknown_error(&picks);
        let ran = self.results(&picks, &scope);
        self.finish(Some(&scope), ran, unknown)
    }

    /// The error that stops a `ci` run given no `--base` whose checkout has no remote-tracking base.
    fn remote_base_missing(&self) -> Option<RunError> {
        if self.request.trigger != Trigger::Ci || self.request.base.is_some() {
            return None;
        }
        match scope::remote_base_missing(&self.root) {
            Ok(why) => why.map(RunError::environment),
            Err(e) => Some(RunError::environment(format!(
                "could not look for a base ref: {e}"
            ))),
        }
    }

    /// The config whose trigger settings the run uses: the target branch tip's when its policy
    /// differs from the merge base's, else the merge base's when its policy is readable, so a
    /// change cannot narrow the scope or drop the budget its required checks get.
    fn policy(&self) -> &Config {
        self.tip
            .as_ref()
            .or(self.base.as_ref())
            .unwrap_or(&self.loaded.config)
    }

    /// Whether the change's class requires `check` and enforces it: the merge base's required
    /// checks when its policy is readable, otherwise the change's own blocking checks; none
    /// without a policy, with no merge base and no `risk` in the change's config, or while the
    /// class is only observed.
    fn requires(&self, check: &Check) -> bool {
        if self.risk.as_ref().is_none_or(|r| r.enforced == Some(false)) {
            return false;
        }
        if self.requires_none {
            return false;
        }
        if !checks::counts(check, self.class_requires()) {
            return false;
        }
        match self.checks().required_names() {
            Some(names) => names.contains(&check.name.as_str()),
            None => !check.advisory,
        }
    }

    fn class_requires(&self) -> Option<u8> {
        self.risk.as_ref().and_then(|r| r.requires)
    }

    fn checks(&self) -> Checks<'_> {
        Checks::new(
            &self.loaded.config,
            self.base.as_ref(),
            self.tip.as_ref(),
            self.request.trigger,
        )
    }

    /// Runs the picks stage by stage; without `stages` they all form one stage.
    fn results(&self, picks: &[Pick<'_>], scope: &Resolved) -> Ran {
        let config = &self.loaded.config;
        let group: Vec<Option<usize>> = picks
            .iter()
            .map(|p| match (picked(p), config.stages.is_empty()) {
                (None, _) => None,
                (Some(_), true) => Some(0),
                (Some(check), false) => config.stage_of(check),
            })
            .collect();
        let mut slots: Vec<Option<CheckResult>> = picks.iter().map(|_| None).collect();
        let mut skipped: Vec<Option<Stop>> = Vec::new();
        let mut stop: Option<Stop> = None;
        let mut deferred: Vec<usize> = Vec::new();
        for stage in 0..config.stages.len().max(1) {
            let members: Vec<usize> = (0..picks.len())
                .filter(|&i| group.get(i).copied().flatten() == Some(stage))
                .collect();
            if stop.is_none() && !members.is_empty() {
                stop = self.budget_stop(stage);
            }
            skipped.push(stop.clone().filter(|_| !members.is_empty()));
            match &stop {
                Some(stop) => {
                    for &i in &members {
                        let (Some(pick), Some(slot)) = (picks.get(i), slots.get_mut(i)) else {
                            continue;
                        };
                        *slot = match pick {
                            Pick::Run(owned) => Some(self.stage_skip(owned.check, stop)),
                            other => match self.prepare(other, scope) {
                                Prepared::Done(result) => Some(*result),
                                Prepared::Plan(_)
                                | Prepared::Regenerate(_)
                                | Prepared::Builtin(_)
                                | Prepared::Nothing => None,
                            },
                        };
                    }
                }
                None => {
                    let (last, now): (Vec<usize>, Vec<usize>) = members
                        .iter()
                        .partition(|&&i| picks.get(i).is_some_and(runs_last));
                    deferred.extend(last);
                    self.run_group(picks, &now, scope, &mut slots);
                    let done: Vec<&CheckResult> = members
                        .iter()
                        .filter_map(|&i| slots.get(i)?.as_ref())
                        .collect();
                    let failed = stages::failed(&done);
                    if let (Some(name), false) = (config.stages.get(stage), failed.is_empty()) {
                        stop = Some(Stop::Blocked {
                            stage: name.clone(),
                            failed,
                        });
                    }
                }
            }
        }
        self.run_group(picks, &deferred, scope, &mut slots);
        self.staged(picks, &group, slots, &skipped)
    }

    /// The stop that skips `stage` when the policy opts in and the trigger's budget is spent.
    fn budget_stop(&self, stage: usize) -> Option<Stop> {
        if self.policy().budgets.stages != StageBudget::Skip {
            return None;
        }
        let trigger = self.request.trigger;
        let budget = self.policy().trigger(trigger).budget.map(|b| b.duration);
        stages::past_budget(
            self.loaded.config.stages.get(stage)?,
            self.timer.elapsed(),
            budget,
            trigger,
        )
    }

    fn stage_skip(&self, check: &Check, stop: &Stop) -> CheckResult {
        let findings = vec![stop.finding(&check.name)];
        self.unrun(
            &check.name,
            Some(check),
            CheckStatus::Skipped,
            findings,
            None,
            Vec::new(),
        )
    }

    /// The results with their stages, each stage's entry, and the run's `stage-budget` finding.
    fn staged(
        &self,
        picks: &[Pick<'_>],
        group: &[Option<usize>],
        slots: Vec<Option<CheckResult>>,
        skipped: &[Option<Stop>],
    ) -> Ran {
        let names = &self.loaded.config.stages;
        let mut results: Vec<(usize, CheckResult)> = Vec::new();
        for (i, slot) in slots.into_iter().enumerate() {
            let Some(mut result) = slot else { continue };
            let stage = group.get(i).copied().flatten().unwrap_or(0);
            result.entry.stage = names.get(stage).cloned();
            results.push((stage, result));
        }
        let mut ran = Ran::default();
        if !names.is_empty() {
            let entries = names.iter().enumerate().map(|(stage, name)| {
                let members: Vec<&CheckResult> = results
                    .iter()
                    .filter(|(s, _)| *s == stage)
                    .map(|(_, r)| r)
                    .collect();
                stages::entry(name, &members, skipped.get(stage).and_then(Option::as_ref))
            });
            ran.stages = Some(entries.collect());
        }
        let budget_stop = skipped
            .iter()
            .flatten()
            .find(|s| matches!(s, Stop::Budget { .. }));
        if let Some(stop) = budget_stop {
            let by_budget: Vec<(String, bool)> = results
                .iter()
                .filter(|(_, r)| r.findings.iter().any(|f| f.rule == stages::BUDGET_SKIPPED))
                .map(|(_, r)| {
                    let advisory = picks
                        .iter()
                        .filter_map(picked)
                        .any(|c| c.name == r.entry.name && c.advisory);
                    (r.entry.name.clone(), advisory)
                })
                .collect();
            ran.finding = Some(stages::budget_finding(stop, &by_budget));
            ran.budget_skipped = by_budget.into_iter().map(|(n, _)| n).collect();
        }
        ran.results = results.into_iter().map(|(_, r)| r).collect();
        ran
    }

    /// Plans and runs the picks at `members` together, filling their slots.
    fn run_group(
        &self,
        picks: &[Pick<'_>],
        members: &[usize],
        scope: &Resolved,
        slots: &mut [Option<CheckResult>],
    ) {
        let mut plans = Vec::new();
        let mut plan_slots = Vec::new();
        let mut regenerates = Vec::new();
        let mut builtins = Vec::new();
        for &i in members {
            let Some(pick) = picks.get(i) else { continue };
            match self.prepare(pick, scope) {
                Prepared::Plan(plan) => {
                    plan_slots.push(i);
                    plans.push(plan);
                }
                Prepared::Regenerate(job) => regenerates.push((i, job)),
                Prepared::Builtin(job) => builtins.push((i, job)),
                Prepared::Nothing => {}
                Prepared::Done(result) => {
                    if let Some(slot) = slots.get_mut(i) {
                        *slot = Some(*result);
                    }
                }
            }
        }
        let executed = exec::run_all(&self.root, &self.run_id, &plans);
        let started = |run: &exec::UnitRun| {
            run.unit.actors && matches!(run.outcome, Ok(crate::process::Outcome::Ran(_)))
        };
        if executed.iter().flat_map(|e| &e.runs).any(started) {
            self.actors_forwarded.store(true, Ordering::Relaxed);
        }
        for ((plan, done), slot) in plans.iter().zip(executed).zip(plan_slots) {
            if let Some(entry) = slots.get_mut(slot) {
                *entry = Some(judge::judge(plan, done));
            }
        }
        for (slot, job) in regenerates {
            if let Some(entry) = slots.get_mut(slot) {
                *entry = Some(regenerate::run(&job));
            }
        }
        for (slot, job) in builtins {
            if let Some(entry) = slots.get_mut(slot) {
                *entry = Some(builtin::run(&job));
            }
        }
    }

    /// A `clean-tree` or `test-weakening` check's job, judged on the run's tree.
    fn builtin_job<'p>(&'p self, owned: Owned<'p>) -> builtin::Job<'p> {
        builtin::Job {
            root: &self.root,
            run_id: &self.run_id,
            config: owned.config,
            check: owned.check,
            tree: &self.tree,
            trigger: self.request.trigger,
            required: self.requires(owned.check),
            base: self.request.base.as_deref(),
            autocrlf: &self.autocrlf,
        }
    }

    /// A `regenerated` check's job, judged on the run's tree.
    fn regenerate_job<'p>(&'p self, owned: Owned<'p>) -> Option<regenerate::Job<'p>> {
        let CheckForm::Builtin {
            regenerate: Some(spec),
            ..
        } = &owned.check.form
        else {
            return None;
        };
        Some(regenerate::Job {
            root: &self.root,
            run_id: &self.run_id,
            config: owned.config,
            check: owned.check,
            spec,
            tree: &self.tree,
            trigger: self.request.trigger,
            required: self.requires(owned.check),
        })
    }

    fn prepare<'p>(&'p self, pick: &Pick<'p>, scope: &Resolved) -> Prepared<'p> {
        let unrun = |check: &Check, status, findings, reason, files| {
            Box::new(self.unrun(&check.name, Some(check), status, findings, reason, files))
        };
        match pick {
            Pick::Run(owned)
                if matches!(
                    owned.check.form,
                    CheckForm::Builtin {
                        builtin: Builtin::CleanTree | Builtin::TestWeakening,
                        ..
                    }
                ) =>
            {
                Prepared::Builtin(Box::new(self.builtin_job(*owned)))
            }
            Pick::Run(owned) if matches!(owned.check.form, CheckForm::Builtin { .. }) => {
                match self.regenerate_job(*owned) {
                    Some(job) => Prepared::Regenerate(Box::new(job)),
                    None => Prepared::Done(unrun(
                        owned.check,
                        CheckStatus::NotRun,
                        Vec::new(),
                        Some(RunError::internal(format!(
                            "checks.{}: this builtin has no settings to run with",
                            owned.check.name
                        ))),
                        Vec::new(),
                    )),
                }
            }
            Pick::Run(owned) => {
                let required = self.requires(owned.check);
                let trigger = self.request.trigger;
                let planned = match &owned.check.form {
                    CheckForm::Native { tool } => {
                        match self.native_plan(*owned, tool, scope, required) {
                            Ok(planned) => planned,
                            Err(result) => return Prepared::Done(result),
                        }
                    }
                    _ => plan::plan(
                        &self.root,
                        owned.config,
                        trigger,
                        owned.check,
                        scope,
                        required,
                    ),
                };
                match planned {
                    Planned::Run(plan) => Prepared::Plan(plan),
                    Planned::Skip {
                        check,
                        files,
                        findings,
                    } => Prepared::Done(unrun(check, CheckStatus::Skipped, findings, None, files)),
                    Planned::NotRun { check, reason } => Prepared::Done(unrun(
                        check,
                        CheckStatus::NotRun,
                        Vec::new(),
                        Some(reason),
                        Vec::new(),
                    )),
                }
            }
            Pick::Skip(check, f) => Prepared::Done(unrun(
                check,
                CheckStatus::Skipped,
                vec![(**f).clone()],
                None,
                Vec::new(),
            )),
            Pick::Unknown(_) => Prepared::Nothing,
        }
    }

    /// A native check's plan, from its tool's `describe`; a tool garita cannot read is not-run,
    /// with a `contract-version` finding when it speaks another major of the contract.
    fn native_plan<'p>(
        &'p self,
        owned: Owned<'p>,
        tool: &str,
        scope: &Resolved,
        required: bool,
    ) -> Result<Planned<'p>, Box<CheckResult>> {
        let check = owned.check;
        let trigger = self.request.trigger;
        let program = native::program(tool, &native::check_dir(&self.root, check));
        let timeout = owned.config.timeout(check, trigger);
        match self.describes.get(&program, &self.root, timeout) {
            Ok(description) => Ok(native::plan(
                &self.root,
                owned.config,
                trigger,
                check,
                scope,
                required,
                &program,
                &description,
                self.actors.as_deref(),
            )),
            Err(refusal) => {
                let message = format!("checks.{}: {}", check.name, refusal.error.message);
                let findings = if refusal.incompatible() {
                    let rule = "contract-version";
                    let message = refusal.error.message.clone();
                    vec![finding(&check.name, Severity::Error, rule, message)]
                } else {
                    Vec::new()
                };
                Err(Box::new(self.unrun(
                    &check.name,
                    Some(check),
                    CheckStatus::NotRun,
                    findings,
                    Some(refusal.error.with_message(message)),
                    Vec::new(),
                )))
            }
        }
    }

    /// A check whose tool never ran; its output file says why.
    fn unrun(
        &self,
        name: &str,
        check: Option<&Check>,
        status: CheckStatus,
        findings: Vec<Finding>,
        not_run: Option<RunError>,
        files: Vec<String>,
    ) -> CheckResult {
        let now = SystemTime::now();
        let why: Vec<&str> = not_run
            .iter()
            .map(|e| e.message.as_str())
            .chain(findings.iter().map(|f| f.message.as_str()))
            .collect();
        let output = receipts::output_path(&self.root, &self.run_id, name)
            .ok()
            .filter(|path| fs::write(path, format!("garita: {}\n", why.join("\n"))).is_ok());
        let tail = output.as_deref().map(exec::read_tail).unwrap_or_default();
        let record = Record {
            command: check.map(declared_command).unwrap_or_default(),
            files,
            started: now,
            finished: now,
            exit_code: None,
            output,
            tail,
        };
        let kind = check.map_or(CheckKind::Other, |c| judge::kind_of(c, adapter_of(c)));
        CheckResult::without_run(
            self.request.trigger,
            name,
            kind,
            status,
            findings,
            not_run,
            record,
        )
    }

    fn finish(self, scope: Option<&Resolved>, ran: Ran, error: Option<RunError>) -> Outcome {
        let Ran {
            mut results,
            stages,
            finding: stage_budget,
            budget_skipped,
        } = ran;
        record::attach_output(&self.root, &mut results);
        let mut findings: Vec<Finding> = self.risk_findings.clone();
        if let Some(base) = &self.base {
            let ran = |name: &str| results.iter().any(|r| r.entry.name == name);
            let trigger = self.request.trigger;
            let (head, tip) = (&self.loaded.config, self.tip.as_ref());
            findings.extend(checks::from_base(head, base, tip, trigger, ran));
            if let Some(tip) = tip {
                findings.extend(checks::from_tip(head, tip, trigger, ran));
            }
        }
        findings.extend(scope.map(|s| s.findings.clone()).unwrap_or_default());
        findings.extend(results.iter().flat_map(|r| r.findings.iter().cloned()));
        findings.extend(stage_budget);
        findings.extend(self.trigger_budget());
        let reasons: Vec<&RunError> = error
            .iter()
            .chain(results.iter().filter_map(|r| r.not_run.as_ref()))
            .collect();
        let error = RunError::combine(&reasons);
        if error.is_none() {
            findings.extend(self.actors_unused());
        }
        let trigger = self.request.trigger;
        let started_at = crate::clock::rfc3339(self.started);
        let receipt_path = file_name(&started_at, trigger, &self.run_id)
            .map(|name| format!("{}/{name}", receipts::DIR))
            .ok();
        let context = RunContext {
            trigger: Some(trigger),
            commit: self.commit.as_ref().map(|c| c.as_str().to_string()),
            tree: Some(self.tree.as_str().to_string()),
            scope: scope.map(Resolved::report_scope),
            receipt: receipt_path,
            without_files: without_files(&self.checks()),
        };
        let entries: Vec<CheckEntry> = results.iter().map(|r| r.entry.clone()).collect();
        let required = if self.requires_none {
            Vec::new()
        } else {
            required(
                &self.checks(),
                self.class_requires(),
                trigger,
                scope,
                &self.touched,
                &entries,
                &findings,
            )
        };
        let risk = self.risk.clone().map(|risk| risk.with_required(required));
        if let Some(risk) = &risk {
            let unmet = unmet(risk, &findings);
            findings.extend(unmet);
            findings.extend(missed(risk));
        }
        let mut report = Report::from_run(context, entries, findings, error);
        report.stages = stages;
        report.risk = Some(risk);
        if report.status == RunStatus::Fail && !budget_skipped.is_empty() {
            report.set_next(budget_next(
                trigger,
                &report.checks,
                &report.findings,
                &budget_skipped,
            ));
        }
        let finished_at = crate::clock::rfc3339(self.clock.now());
        let facts = RunFacts {
            run_id: &self.run_id,
            started_at: &started_at,
            finished_at: &finished_at,
            trigger,
            commit: self.commit.clone(),
            tree: self.tree.clone(),
            worktree: self.worktree.clone(),
            dirty: self.dirty,
            config_hash: self.loaded.hash.as_str(),
            version: &self.request.version,
            scope: scope.map_or(self.policy().trigger(trigger).scope, |s| s.kind),
        };
        let receipt = record::receipt(&facts, &results, &report);
        match receipts::write(&self.root, &receipt) {
            Ok(_) => report.findings.extend(self.prune()),
            Err(e) => {
                let message = format!("could not write the receipt: {e}");
                report
                    .findings
                    .push(run_finding(Severity::Info, "receipt-unwritten", message));
                report.receipt = None;
            }
        }
        Outcome { report }
    }

    fn actors_unused(&self) -> Option<Finding> {
        if self.request.actors.is_none() || self.actors_forwarded.load(Ordering::Relaxed) {
            return None;
        }
        let message = if self.request.base.is_none() {
            "the --actors file was ignored: this run has no --base, and only a run with a base \
             ref forwards it"
        } else {
            "the --actors file was given to no check: only a native check whose gate command \
             takes --actors receives it, and only when that check runs"
        };
        Some(run_finding(
            Severity::Info,
            "actors-unused",
            message.to_string(),
        ))
    }

    fn prune(&self) -> Option<Finding> {
        let keep = usize::try_from(self.loaded.config.receipts_keep).unwrap_or(usize::MAX);
        let e = receipts::prune(&self.root, keep).err()?;
        let message = format!("could not prune old receipts: {e}");
        Some(run_finding(Severity::Info, "receipts-unpruned", message))
    }

    fn trigger_budget(&self) -> Option<Finding> {
        let trigger = self.request.trigger;
        let budget = self.policy().trigger(trigger).budget?.duration;
        let took = self.timer.elapsed();
        (took > budget).then(|| {
            let severity = match self.policy().budgets.on_exceed {
                OnExceed::Fail => Severity::Error,
                OnExceed::Warn | OnExceed::Demote => Severity::Warning,
            };
            let message = format!(
                "the {} trigger took {}, over its budget of {}",
                trigger.as_str(),
                seconds(took),
                seconds(budget)
            );
            run_finding(severity, "budget", message)
        })
    }
}

/// What a pick comes to before anything runs.
enum Prepared<'a> {
    Plan(plan::Plan<'a>),
    Regenerate(Box<regenerate::Job<'a>>),
    /// A `clean-tree` or `test-weakening` check.
    Builtin(Box<builtin::Job<'a>>),
    /// The result of a check that will not run.
    Done(Box<CheckResult>),
    /// A name that is not a check.
    Nothing,
}

/// What running the picks produced.
#[derive(Default)]
struct Ran {
    results: Vec<CheckResult>,
    /// One entry per declared stage; `None` when the config declares none.
    stages: Option<Vec<StageEntry>>,
    /// The run's `stage-budget` finding.
    finding: Option<Finding>,
    /// The checks skipped past the trigger's budget.
    budget_skipped: Vec<String>,
}

/// Whether the pick is a `clean-tree` check, which runs after every check of every stage that
/// ran, so it holds them all to leaving the tree as it was (RFC-1 §10).
fn runs_last(pick: &Pick<'_>) -> bool {
    matches!(
        pick,
        Pick::Run(owned) if matches!(
            owned.check.form,
            CheckForm::Builtin { builtin: Builtin::CleanTree, .. }
        )
    )
}

/// The check a pick names, when it names one in the config.
fn picked<'a>(pick: &Pick<'a>) -> Option<&'a Check> {
    match pick {
        Pick::Run(owned) => Some(owned.check),
        Pick::Skip(check, _) => Some(check),
        Pick::Unknown(_) => None,
    }
}

/// After a budget skip: the failing checks and those with an error, then the skipped ones, by
/// name at the same trigger.
fn budget_next(
    trigger: Trigger,
    checks: &[CheckEntry],
    findings: &[Finding],
    skipped: &[String],
) -> NextAction {
    let has_error = |name: &str| {
        findings
            .iter()
            .any(|f| f.severity == Severity::Error && f.check.as_deref() == Some(name))
    };
    let names: Vec<&str> = checks
        .iter()
        .filter(|c| c.status == CheckStatus::Fail || has_error(&c.name))
        .map(|c| c.name.as_str())
        .filter(|name| !skipped.iter().any(|s| s == name))
        .chain(skipped.iter().map(String::as_str))
        .collect();
    let argv = rerun_argv(Some(trigger), &names, &[]);
    NextAction::run(argv, stages::budget_reason(skipped.len()))
}

/// One usage error naming every name that is not a check, or `None` when all are.
fn unknown_error(picks: &[Pick<'_>]) -> Option<RunError> {
    let names: Vec<String> = picks
        .iter()
        .filter_map(|p| match p {
            Pick::Unknown(name) => Some(format!("`{name}`")),
            _ => None,
        })
        .collect();
    let message = match names.as_slice() {
        [] => return None,
        [one] => format!("{one} is not a check in the config"),
        many => format!("{} are not checks in the config", many.join(", ")),
    };
    Some(RunError::usage(message))
}

/// The checks the class counts, each with its status when it ran: every one the merge base
/// requires, else every check that ran and is not advisory. One that crashed, timed out or
/// carries a `no-op`, which judging raises only when the whole check examined nothing, has
/// failed, even while the class is observed and its `crash` or `no-op` finding keeps its own
/// severity. One the merge base's `{files}` or `globs` definition skipped for no
/// input is met (RFC-3 §3), unless `--files` set the scope or the definition selects a path the
/// class was matched on. A System 1 check counts only where the class requires System 1 and the
/// check is enforced. A check demoted at `commit` or `push` is left to its later trigger, since
/// the class binds only at `ci` and `merge` (RFC-3 §5); demoted there, it is unmet.
fn required(
    checks: &Checks<'_>,
    requires: Option<u8>,
    trigger: Trigger,
    scope: Option<&Resolved>,
    touched: &[String],
    entries: &[CheckEntry],
    findings: &[Finding],
) -> Vec<RequiredCheck> {
    let has = |name: &str, rules: &[&str]| {
        findings
            .iter()
            .any(|f| rules.contains(&f.rule.as_str()) && f.check.as_deref() == Some(name))
    };
    let failed = |name: &str| has(name, &["crash", "no-op"]);
    let no_input = |entry: &CheckEntry| {
        entry.status == CheckStatus::Skipped
            && checks.required_names().is_some()
            && checks.find(&entry.name).is_some_and(|o| {
                skips_for_input(o.check)
                    && scope.is_some_and(|s| !s.explicit)
                    && !selected_by(o.check, touched)
            })
            && has(&entry.name, &["no-input"])
    };
    let names: Vec<&str> = match checks.required_names() {
        Some(names) => names.to_vec(),
        None => entries
            .iter()
            .filter(|e| !checks.find(&e.name).is_some_and(|o| o.check.advisory))
            .map(|e| e.name.as_str())
            .collect(),
    };
    let system = |name: &str| checks.find(name).map(|o| o.check);
    let deferred = |name: &str| {
        matches!(trigger, Trigger::Commit | Trigger::Push)
            && entries
                .iter()
                .any(|e| e.name == name && e.status == CheckStatus::Skipped)
            && has(name, &["demoted"])
    };
    names
        .into_iter()
        .filter(|name| system(name).is_none_or(|c| checks::counts(c, requires)))
        .filter(|name| !deferred(name))
        .map(|name| {
            let entry = entries.iter().find(|e| e.name == name);
            RequiredCheck {
                check: name.to_string(),
                system: system(name).map_or(0, Check::system),
                status: match entry {
                    Some(_) if failed(name) => Some(CheckStatus::Fail),
                    entry => entry.map(|e| e.status),
                },
                met_by: entry.filter(|e| no_input(e)).map(|_| MetBy::NoInput),
            }
        })
        .collect()
}

/// A `risk` error on each check an enforced class requires that ended without meeting it
/// (RFC-3 §3), so the run blocks and its re-run names the check. A check skipped because the run
/// stopped before its stage gets none: the failure or budget stop already blocks, and its
/// `next_action` is the re-run.
fn unmet(risk: &Risk, findings: &[Finding]) -> Vec<Finding> {
    let Some(class) = risk
        .class
        .as_deref()
        .filter(|_| risk.enforced == Some(true))
    else {
        return Vec::new();
    };
    let why = |name: &str, status: CheckStatus| {
        findings
            .iter()
            .filter(|f| f.check.as_deref() == Some(name))
            .find_map(|f| match f.rule.as_str() {
                "demoted" => Some("was demoted"),
                "no-input" => Some("was skipped for no input, which does not count here"),
                "crash" => Some("crashed"),
                "no-op" => Some("examined nothing"),
                _ => None,
            })
            .unwrap_or(match status {
                CheckStatus::NotRun => "could not run",
                CheckStatus::Skipped => "was skipped",
                _ => "failed",
            })
    };
    let blocked = |name: &str| {
        findings.iter().any(|f| {
            f.check.as_deref() == Some(name)
                && [stages::BLOCKED, stages::BUDGET_SKIPPED].contains(&f.rule.as_str())
        })
    };
    risk.required
        .iter()
        .filter(|r| !r.meets() && !blocked(&r.check))
        .filter_map(|r| {
            let message = format!(
                "the `{class}` class requires `{}`, which {}, so the class is not met",
                r.check,
                why(&r.check, r.status?)
            );
            Some(finding(&r.check, Severity::Error, "risk", message))
        })
        .collect()
}

/// The `risk` finding for a class that is only observed and whose requirements were not met.
fn missed(risk: &Risk) -> Option<Finding> {
    if risk.enforced != Some(false) || risk.met != Some(false) {
        return None;
    }
    let mut listed: Vec<String> = risk
        .required
        .iter()
        .filter(|r| !r.meets())
        .filter_map(|r| Some(format!("`{}` ({})", r.check, status_word(r.status?))))
        .collect();
    if let Some(requires) = risk.requires.filter(|_| listed.is_empty()) {
        listed.push(format!("no required check reached system {requires}"));
    }
    let message = format!(
        "the `{}` class is observed, not enforced, and its required checks were not met: {}",
        risk.class.as_deref()?,
        listed.join(", ")
    );
    Some(run_finding(Severity::Info, "risk", message))
}

fn status_word(status: CheckStatus) -> &'static str {
    match status {
        CheckStatus::Pass => "pass",
        CheckStatus::Warn => "warn",
        CheckStatus::Fail => "fail",
        CheckStatus::Skipped => "skipped",
        CheckStatus::NotRun => "not-run",
    }
}

/// The `run` checks whose command has no `{files}`.
fn without_files(checks: &Checks<'_>) -> BTreeSet<String> {
    checks
        .iter()
        .filter(|o| matches!(o.check.form, CheckForm::Run { .. }) && !takes_files(o.check))
        .map(|o| o.check.name.clone())
        .collect()
}

/// Whether a check can be skipped for having no input: it is given files, or a `run` check
/// declares `globs`.
fn skips_for_input(check: &Check) -> bool {
    takes_files(check) || (matches!(check.form, CheckForm::Run { .. }) && !check.globs.is_empty())
}

/// Whether `paths` include one that the definition selects: for a check without `{files}`, which
/// runs over the whole tree, one its globs and excludes leave; else one it is given.
fn selected_by(check: &Check, paths: &[String]) -> bool {
    if takes_files(check) {
        plan::selects(check, paths)
    } else {
        !plan::inputs(check, paths).is_empty()
    }
}

/// Whether a check is given the files in scope; a native check is given paths only through
/// its `globs`.
fn takes_files(check: &Check) -> bool {
    match &check.form {
        CheckForm::Run { command, .. } => command.placeholders().contains(&Placeholder::Files),
        CheckForm::Native { .. } => !check.globs.is_empty(),
        CheckForm::Builtin { .. } => false,
    }
}

/// Why the config's `requires` rules out this garita, when it does.
pub(crate) fn requires_error(config: &Config, version: &str) -> Option<String> {
    let requires = config.requires.as_ref()?;
    let path = config_file::PATH;
    match satisfies(requires, version) {
        Ok(true) => None,
        Ok(false) => Some(format!(
            "{path}: requires: this config needs garita {}, and this is garita {version}",
            requires.text
        )),
        Err(e) => Some(format!(
            "{path}: requires: garita's own version `{version}` cannot be compared: {e}"
        )),
    }
}

fn declared_command(check: &Check) -> String {
    match &check.form {
        CheckForm::Run { run, .. } => run.clone(),
        CheckForm::Native { tool } => format!("native: {tool}"),
        CheckForm::Builtin { builtin, .. } => format!("builtin: {}", builtin.as_str()),
    }
}

fn adapter_of(check: &Check) -> Option<garita_core::adapter::Adapter> {
    match &check.form {
        CheckForm::Run { parser, .. } => {
            garita_core::adapter::Adapter::from_parser_name(parser).ok()
        }
        _ => None,
    }
}
