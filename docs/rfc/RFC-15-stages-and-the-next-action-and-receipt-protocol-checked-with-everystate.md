---
Stable-Id: 01M9GQPEM1ZVE6X2B9D5597Z4S
Status: Discussion
Date: 2026-12-10
Author: beauwilliams
---
# 15 — Stages and the next_action and receipt protocol, checked with everystate

## Summary

RFC-6 puts a trigger's checks in stages, and RFC-1 §5 and §8, with RFC-3 §3 and §6, say what a
run's verdict, `next_action`, receipt and class `met` are. These are safety rules, and garita's
tests check them one case at a time. This RFC writes them as one TLA+ specification,
`specs/stages/GaritaStages.tla`, with its model configuration `specs/stages/GaritaStages.cfg`. It
states two properties:

1. **Stage order.** A stage after a failed stage never runs, and a check of a stage that did not
   start never counts as met.
2. **The next_action and receipt protocol.** Every run reaches one verdict, and a run whose class
   is enforced never passes with a required check unmet. `next_action` is null exactly when the run
   passes or warns, names only checks that failed, that the budget skipped, or that an enforced
   class requires and that ended unmet, and the receipt's `result` follows the verdict.

everystate model-checks the specification, and `everystate conform` checks garita's own run reports
against it: `scripts/stage-conform.sh` runs the built garita in fixture repositories, turns each
report into a trace, and requires every trace to be a behaviour of the specification and every
hand-edited report that breaks a property to be rejected. CI runs that one script.

Writing the rules down found one place where garita did not keep them: a run whose enforced class
had a required check skipped by demotion passed with `met` false. BUG-5 records it, and #172 fixed
it.

## Amends

Nothing. This record restates rules other records decided and adds a check that garita keeps them.
Where the restatement had to choose, it follows the records over the code (§4).

## Motivation

**Tests sample; a model checker covers.** `rust/crates/garita-io/tests/engine/stages.rs` runs a
handful of staged configurations, and each asserts what one run reports. The rules are about every
run: no ordering of stage outcomes, budget skips, advisory checks and class requirements may start
a stage after a failure or let a run pass with a requirement unmet. A model with three checks and
two stages has 4,450,944 distinct states, and everystate visits all of them in under a minute.

**A report is the contract, so it is what should be checked.** The model alone says the rules are
consistent with each other. It does not say the binary keeps them. `everystate conform` closes that
gap: it takes a run that really happened, recorded as observations, and says whether the
specification allows it. The run report already records everything the properties talk about:
each check's and each stage's status, the finding that says why a check was skipped,
`next_action_argv`, `risk.required`, `risk.met`, and the receipt whose `result` it names.

**It already found a gap.** RFC-3 §3 says that missing a class's requirement is a `risk` finding at
`error`. garita raised that finding only for an observed class, at `info`. For an enforced class it
relied on the required check's own status to fail the run, and a required check that was skipped
for demotion has no failing status: the run passed, exit 0, beside `met: false`. The specification
encodes RFC-3's rule, so conform rejected that report (BUG-5, fixed by #172).

## Proposal

### 1. The model

One `garita run` of one trigger. The run's configuration is chosen in the initial state, so the
model checker tries every one:

| Variable | Stands for |
|---|---|
| `stageOf` | the stage each check belongs to, `0` when the trigger did not select it |
| `required` | the checks the change's class requires (RFC-3 §6 `required`) |
| `enforced` | the class is enforced, not observed (RFC-3 §3) |
| `advisory` | the advisory checks (RFC-1 §9) |
| `budgetSkip` | `budgets.stages: skip` (RFC-6 §2) |
| `run` | the worst finding about the run that no check made: none, `warning` or `error` |

and the run's state:

| Variable | Stands for |
|---|---|
| `check` | each check's status: `pending`, a status of a check that ran (`pass`, `warn`, `fail`, `not-run`, or `skipped` for `no-input` or `demoted`), or `stage-blocked` or `stage-budget-skipped` for a check of a stage that did not start |
| `stage` | each stage's status (RFC-6 §3) |
| `stop` | why later stages do not start: none, `stage-blocked` or `stage-budget` |
| `metBy` | the skipped checks a counted `no-input` skip lets meet the class (RFC-3 §3) |
| `status` | `running`, then the verdict |
| `next` | `next_action`: none, `doctor`, `describe`, the whole trigger, or a set of checks |
| `receipt` | the receipt's `result`, or `unwritten` (RFC-1 §5 `receipt-unwritten`) |
| `met` | `risk.met`: `true`, `false` or `null` |

Seven actions move it. `RunStage(s)` runs stage `s` when every earlier stage is settled and nothing
has stopped the run; each of its checks ends in a status of a check that ran, and the stage fails
when one failed or could not start. `BudgetStop(s)` stops the run before stage `s` when the policy
opts in. `SkipStage(s)` skips a stage after a stop, giving each of its checks the stop's rule.
`PassOver(s)` marks a stage with no selected check `empty`. `Abort` is a run that could not start,
`not-run` with `next_action` `garita doctor`, or `garita describe` after a usage error. `Decide`
reaches the verdict once every stage is settled, by RFC-1 §5: `not-run` wins, then any failure or
error fails, then any warning warns. It computes `met` by RFC-3 §6, and adds RFC-3 §3's error when
an enforced class's requirement is missed: on each required check that ran without meeting the
class (`Unmet`); a miss that is a check a stop skipped fails the run, since the stop blocks it. `next_action` is chosen as
RFC-1's extended contract and RFC-6 §2 say: the failing checks and those with an error, or the
whole trigger when an error belongs to the run, or those checks and the budget-skipped ones after a
budget skip. `Done` lets a finished run stutter.

**What the model leaves out.** Time: whether the budget is spent before a stage is a free choice,
which covers every timing. A check's findings: they are folded into its status, which is how
`status_of` in `garita-io/src/engine/judge.rs` derives it. Findings about the run that no check
made, such as a trigger's `budget` or a finding on the configuration, are one severity, `run`. Check
and stage names: the model numbers them. Systems: every check is system 0, so `reached` and
`requires` are not modelled. The files a `next_action` passes with `--files` are not modelled,
only the checks it names.

### 2. The properties

Property 1, stage order (RFC-6 §2 and §3, RFC-3 §6):

| Name | Says |
|---|---|
| `BlockedStageNeverRuns` | no stage after a failed stage has a status other than `pending`, `skipped` or `empty` |
| `SkippedStageRanNothing` | every check of a `skipped` stage carries the stop's rule |
| `StoppedNeverMet` | a check a stop skipped never meets its class, and `met` is never `true` beside one that is required |
| `StoppedStaysStopped` | a check a stop skipped stays skipped for the rest of the run (an action property) |

Property 2, the next_action and receipt protocol (RFC-1 §5 and §8, RFC-3 §3):

| Name | Says |
|---|---|
| `ReachesVerdict` | every run ends with a verdict (a liveness property, under weak fairness) |
| `VerdictIsFinal` | a verdict, once reached, does not change |
| `NeverPassesUnmet` | a run whose class is enforced passes or warns only when `met` is not `false` |
| `ReceiptFollowsVerdict` | no receipt before the verdict; after it, `PASSED`, `WARNED` or `FAILED` as the verdict is `pass`, `warn` or `fail`, `FAILED` for `not-run`, or `unwritten` |
| `NextActionOnlyOnBlock` | `next_action` is null on `pass` and `warn`, `garita doctor` or `garita describe` on `not-run`, and a re-run on `fail` |
| `NextActionNamesNoBlockedCheck` | a `next_action` that names checks names at least one, and only checks that failed, that the budget skipped, or that are in `Unmet` |

The configuration checks every one: `INVARIANTS` for the state properties, `PROPERTIES` for the
action and liveness ones. Each property fails the model check when the rule it stands for is taken
out of the specification: dropping RFC-3 §3's error breaks `NeverPassesUnmet`, letting a stage
start after a failure breaks `BlockedStageNeverRuns`, a budget `next_action` that names every check
breaks `NextActionNamesNoBlockedCheck`, and a receipt that always says `PASSED` breaks
`ReceiptFollowsVerdict`.

### 3. Checking garita's real reports

`scripts/stage-trace.py` turns one run report, and the receipt it names, into a trace: the initial
state with the run's configuration, one observation per stage in order (`RunStage`, `BudgetStop`
then `SkipStage`, `SkipStage`, or `PassOver`, each with the checks' and stages' statuses so far),
and `Decide` with the verdict, `next_action`, the receipt's `result`, `met` and the `no-input`
skips that met the class. A report with no checks that is `not-run` becomes `Abort`. A run with no
`stages` is one stage whose status the report does not give, so that observation leaves it out.
The configuration comes from the report: `stageOf` from each check's `stage`, `required`,
`enforced` and `met_by` from `risk`, and `run` from the worst finding that names no listed check.
Advisory checks and `budgets.stages` are not in the report, so the converter reads them from the
fixture's `.garita/config.yaml`.

`scripts/stage-conform.sh [GARITA]` does the whole check:

1. It model-checks the specification with `GaritaStages.cfg`, three checks and two stages.
2. It runs GARITA, by default `rust/target/debug/garita`, in one fixture repository per scenario:
   a failed first stage that blocks the next, all stages passing, an advisory warning, an empty
   stage, a check that cannot start, three stages with the middle one failing, a budget skip, a
   budget skip of only advisory checks, a run with no stages that fails and one that passes, an
   observed class, no class at all, a run that cannot start, a usage error, and three runs at `ci`
   under an enforced class: a required check demoted on its second run, a `no-input` skip that
   does not count because the change deletes the only file under the check's globs, and a
   `no-input` skip that counts. Each report must conform. Each trace is checked with the model's
   size set from its report, and with its whole configuration fixed in the initial state, so
   conform chooses only how the run unfolds.
3. It hand-edits copies of real reports to break one rule each, and conform must reject every one:
   a blocked stage that ran, a blocked required check counted as met, a run that passes with a
   required check skipped, a `next_action` that names a blocked check, a failing run with no
   `next_action`, a failing run whose receipt says `PASSED`, a `not-run` whose receipt says
   `PASSED`, a run that fails and re-runs its trigger though no check and no finding about the run
   gave a reason, and a run with no class that warns although a check that is not advisory was
   skipped by the budget.

A trace is one finite run, so conform checks the invariants along it and the temporal properties
are left to the model check. The script takes one to two minutes and prints one line per case.

### 4. Where the specification follows the records over the code

RFC-3 §3 says missing a class's requirement is a `risk` finding at `error`, and the specification
says so in `Decide`. garita did not raise it for an enforced class. When the requirement was
missed because a required check failed or could not start, the run failed or was `not-run` anyway,
and the reports conformed. When it was missed because a required check was skipped for demotion,
the run passed with `met: false`. Running garita twice at `ci` on a configuration whose required
check goes over its budget under `on_exceed: demote` produced that report, and conform rejected it
at `Decide`: the specification allows only `fail` there. BUG-5 records it. #172 fixed it: under an
enforced class each required check that ends unmet gets a `risk` error naming it, so the run fails
and `next_action` re-runs that check by name at the same trigger. The specification follows that
`next_action` (open question 2), and the corpus runs the demoted report and a `no-input` skip that
does not count, both at `ci`.

### 5. In CI

The `contract` job in `.github/workflows/checks.yml` already builds garita. One step after the
build builds everystate 0.4.5 from its crates.io archive, verifies the archive's SHA-256 as the workflows
verify every downloaded tool, and runs `scripts/stage-conform.sh rust/target/debug/garita`. A
workflow change needs the maintainer, so it is a pull request of its own.

The specification is protected: RFC-9's built-in set protects a `.tla` file at any depth, so a
change to it is in the `protected` class and needs a person. Its configuration is not. RFC-9 leaves
`**/*.cfg` out of the built-in set and says a repository protects its own model configurations,
and garita's `.garita/config.yaml` protects no `specs/` path today, so dropping an `INVARIANTS`
line from `GaritaStages.cfg` is a `standard` change (open question 4). The script and the trace
converter are under `scripts/`, in the `standard` class.

## Phases

- **Phase 1:** the specification, its configuration, `scripts/stage-trace.py` and
  `scripts/stage-conform.sh`, with the local run that shows every report conforms and every
  planted violation is caught. The `.tla` file puts it in the `protected` class, so a person
  approves it.
- **Phase 2:** the CI step. Done when `.github/workflows/checks.yml` runs `scripts/stage-conform.sh`
  and it passes on the pull request that adds it.
- **Later:** none. BUG-5 is fixed (#172), and the demoted-requirement scenario is in the corpus.

## Open questions

1. **Policy from the merge base.** MILE-2 names, as optional, a third property: a required check's
   definition and `budgets.stages` are read from the merge base while the change's head moves
   (RFC-6 §2, RFC-3 §3). It needs the head, the merge base and the tip as variables and a report
   that says which definition each check used, which the report does not say today. Should the
   report gain that, so conform can check it?
2. **BUG-5's fix.** Decided by #172: the `risk` error names the required check that ended unmet, so
   `next_action` re-runs that check alone, by name at the same trigger, rather than the whole
   trigger. The specification's `Decide` and `NextActionNamesNoBlockedCheck` follow it.
3. **A larger model.** Three checks and two stages take under a minute. Should CI also check four
   checks and three stages, at the cost of minutes?
4. **Protecting the model configuration.** Should `.garita/config.yaml` add `specs/**` to its
   `protected` list, as RFC-9's template does, so a change to `GaritaStages.cfg` needs a person as
   a change to the specification does?

## Non-goals

- Proving the Rust code. The model is of the protocol, and conform samples the binary on the
  scenarios the script runs; a case no scenario reaches is not checked.
- Replacing the engine tests. They pin messages, argv and files, which the model leaves out.
- `garita judge` and `garita policy`. Their verdicts are other protocols, with their own reports.

## References

- RFC-1 §5 (the verdict, `next_action`), §8 (receipts), §9 (advisory checks).
- RFC-3 §3 (requirements, `no-input`, enforcement) and §6 (`required`, `met`).
- RFC-6 §2 and §3 (stages, the skip rules, the stage entries).
- RFC-9 (protected specs).
- RFC-10: the model-checking pilot on garita-core; this record checks the protocol instead.
- `everystate conform -help`: the trace format.
- BUG-5.
- MILE-2.
