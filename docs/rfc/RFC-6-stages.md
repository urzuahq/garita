---
Stable-Id: 01M8M0TWNXWR2AA46D3RH2HCV4
Status: Draft
Date: 2026-11-29
Author: beauwilliams
---
# 6 — Stages

## Summary

garita runs every check a trigger selects at once, on a pool, in no order. This RFC lets a
repository put its checks in stages. A top-level `stages` list names the stages, in the order they
run, and a check's `stage` key says which one it belongs to. The stages run one after another, and
the checks inside a stage still run in parallel. When a stage fails, garita does not start the
stages after it: each of their checks is reported `skipped`, with a finding that names the stage
that failed. The trigger's budget covers all the stages, and a stage that would start after the
budget is spent is skipped and reported too.

Stages are optional. A configuration without `stages` runs exactly as it does today.

## Motivation

**A failed check makes the slow checks beside it wasted work.** garita starts every selected check
together (`run_all` in `garita-io/src/engine/exec.rs` spreads them over a pool sized to the
machine, with no order between them). When format fails in a second, the test suite started beside
it still runs to the end, and its result is thrown away: the agent fixes the format and runs the
whole trigger again. At `push` and `ci` the slow checks are most of the trigger's budget, so most
of the time a failing run spends goes to checks whose answer nobody reads. The cost grows with
every check a repository adds, and grows fastest for the checks that cost money.

**RFC-3 already promises an order that garita cannot keep.** RFC-3 §3 says a higher system is not
asked until the systems below it pass, so money is not spent on a change that fails lint. With
every check started at once, a System 2 reviewer is asked in the same moment as the linter. Stages
are the mechanism that promise needs.

**The run report can already say it.** `skipped` is a check status in the run profile garita
implements (the vendored `run-report.schema.json` lists `pass`, `warn`, `fail`, `skipped` and
`not-run`), and garita already reports `skipped` for a check with no input (`no-input`) and for a
demoted check (`demoted`). A check skipped because an earlier stage failed is the same status with
a different finding. No consumer has to learn a new word.

**garita does not hash inputs** (RFC-1 §10), so it cannot skip a check because its inputs did not
change. Stopping on the first failing stage is the saving that is open to it without a cache.

## Proposal

### 1. Configuration

```yaml
stages: [static, test, review]   # the order they run in

checks:
  format:
    run: oxfmt --check {files}
    parser: oxfmt
    stage: static
  lint:
    run: oxlint {files}
    parser: oxlint
    stage: static
  test:
    run: cargo test --workspace
    stage: test
  test-review:
    system: 2
    run: reviewer --diff {base}
    parser: verdict
    stage: review
    on: [ci, merge]
```

- **The names and the order are the repository's.** garita ships no stage names, as it ships no
  class names (RFC-3 §3). `stages` is a list; its order, not the names, says what runs first.
  Names are unique and non-blank, and the list is not empty.
- **`stage` names a declared stage.** A `stage` that names no stage in `stages` is a configuration
  error, and so is a `stage` on any check when the configuration declares no `stages`.
- **A check without `stage` runs in the last stage.** A repository can add stages to a working
  configuration by naming only the checks it wants first, and a check nobody placed never runs
  before the checks that were placed.
- **A stage is the same at every trigger.** A check's `on` list still decides where it runs. A stage
  none of whose checks runs at a trigger is passed over there and reported as empty (§3); it is not
  a finding.
- An unknown key and every other rule of RFC-1 §3 apply as before.

### 2. How a run goes

1. garita selects the trigger's checks as it does today (RFC-1 §2, §4): `on`, a check named on the
   command line, demotion.
2. It groups them by stage and runs the stages in the order `stages` gives. Inside a stage the
   checks run in parallel, as every check does today, and `via` checks still run one after another
   (RFC-2 §5).
3. When a stage has finished, garita decides whether the next one starts.

**A stage fails** when any of its checks has the status `fail`, or could not start (`not-run`). A
check that warned, an advisory check whose findings are capped at `warning` (RFC-1 §9), and a crash
at `warning` under `on_crash: warn` do not fail a stage. A check skipped inside the stage, for
`no-input` or `demoted`, does not fail it.

**After a failed stage**, garita starts no later stage. Every check of every later stage that the
trigger selected gets an entry with status `skipped` and one finding:

| Field | Value |
|---|---|
| `rule` | `stage-blocked` |
| `severity` | `info` |
| `check` | the skipped check |
| `message` | `not run: stage static failed (lint)`, naming the failed stage and its failing checks |

The finding is `info` because it is not the reason the run fails: the failed stage's own findings
are. The run's status follows RFC-1 §5 unchanged, so a run with a failed stage is `fail`, or
`not-run` when a check could not start.

**The trigger's budget covers every stage.** garita measures the trigger from its start. Before it
starts a stage, it compares the time spent with the trigger's budget. When the budget is already
spent, the stage and every stage after it are skipped, and each of their checks gets one finding:

| Field | Value |
|---|---|
| `rule` | `stage-budget` |
| `severity` | from `budgets.on_exceed`: `warning` for `warn` and `demote`, `error` for `fail` |
| `check` | the skipped check |
| `message` | `not run: stage review would start at 61.2s, past the push trigger's budget of 60s` |

A check skipped this way did not run, so it is never a pass. At `warn` it leaves the run at `warn`;
at `fail` it fails the run. The trigger's own `budget` finding (RFC-1 §4) is still reported as well.
garita never cuts a stage short: a check that has started runs to its own timeout (RFC-1 §4),
whatever the trigger has left. A trigger with no budget never skips a stage for time.

**Named checks.** `garita run <check>...` runs the named checks in their stages' order, and the
rules above apply among them: a named check in a later stage is skipped when a named check in an
earlier stage failed.

**Risk classes.** A check that a risk class requires and that was skipped for either reason has not
passed, so the class's `met` is `false` and its `reached` stops below that check's system (RFC-3
§6). Skipping never satisfies a requirement.

### 3. What garita reports

These are additions to garita's extended contract (RFC-1 §5); the run profile is unchanged.

- **On each check's entry, `stage`**: the stage the check belongs to, or absent when the
  configuration declares no `stages`.
- **On the report, `stages`**: one entry per declared stage, in order, or absent when there are none.

```json
{
  "status": "fail",
  "stages": [
    { "name": "static", "status": "fail", "duration_ms": 1180, "checks": ["format", "lint"] },
    { "name": "test", "status": "skipped", "skipped_by": "stage-blocked", "checks": ["test"] },
    { "name": "review", "status": "skipped", "skipped_by": "stage-blocked", "checks": [] }
  ],
  "checks": [
    { "name": "format", "stage": "static", "status": "pass" },
    { "name": "lint", "stage": "static", "status": "fail" },
    { "name": "test", "stage": "test", "status": "skipped" }
  ],
  "findings": [
    { "check": "lint", "severity": "error", "rule": "oxlint/no-debugger", "file": "src/app.ts" },
    { "check": "test", "severity": "info", "rule": "stage-blocked",
      "message": "not run: stage static failed (lint)" }
  ],
  "next_action": "garita run --trigger push lint --files src/app.ts"
}
```

- A stage's `status` is `pass`, `warn` or `fail` from its checks, as a run's is, `skipped` when it
  did not start, and `empty` when no selected check belongs to it. `skipped_by` is the rule that
  skipped it. `duration_ms` is wall time from its first check's start to its last check's end, and
  is absent for a stage that did not start.
- **`next_action`** names the failing checks of the failed stage, as RFC-1 §5 already says. It does
  not name the skipped ones: once the failed stage passes, the next run reaches them.
- **The receipt** holds the report, so it holds both keys. A check skipped by a stage did not run, so
  demotion (RFC-1 §4), which reads the last receipt in which a check actually ran, passes over it,
  and so do a check's regression median and the receipt pruning that keeps each check's last run.

### 4. What stays the same

- Without `stages`, every selected check starts together and nothing in the report changes.
- A check's own budget, timeout, demotion and `min_severity` are unchanged.
- garita still runs a command directly, with no shell, and still knows nothing of the tools' own
  task graphs (RFC-1 §10).

## Phases

- **Phase 1:** `stages`, `stage`, the two skip rules with `stage-blocked` and `stage-budget`, and the
  `stage` and `stages` report keys. Done when a configuration with a fast stage and a slow stage
  skips the slow one on a failing commit, in a test that runs both through `garita run`, and the
  run report examples in `rust/crates/garita-core/tests/contract/examples` include a staged run.
- **Later:** stages are the order in which RFC-3's systems are asked once System 1 and 2 checks
  exist (RFC-3 Phases).

## Open questions

1. **Stages from systems.** Should a configuration that declares no `stages` but has checks of
   more than one system run them in system order by default, so RFC-3 §3's promise holds without a
   repository writing stages?
2. **Stopping on a warning.** Should a stage be able to say that a warning also stops the stages
   after it, for a repository whose later stages cost money?
3. **A named check alone.** When an agent runs one check by name, should the stage rule still apply,
   or should a single named check always run?

## Non-goals

- A dependency graph between checks. Stages are a list, and a check depends on every stage before
  its own.
- Skipping a check because its inputs did not change. That needs input hashing, which RFC-1 §10
  leaves to the task runners.
- Retrying a failed stage.

## References

- RFC-1 §2 (selection), §4 (budgets, timeouts and demotion), §5 (the run report and `next_action`),
  §10 (no input hashing).
- RFC-2 §5: `via` checks, which run one after another.
- RFC-3 §3 and §6: cumulative `requires`, `met` and `reached`.
- agent-cli-kit RFC-3: the run profile, whose check statuses include `skipped`.
