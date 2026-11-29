---
default: minor
---

Checks run in stages, and a failed stage skips the stages after it.

A top-level `stages` list names the stages in the order they run, and a check's `stage` key places it in one; a check without `stage` runs in the last stage. The checks inside a stage still run in parallel. When a check in a stage fails or could not start, no later stage starts: each of its checks is reported `skipped` with a `stage-blocked` finding at `info` that names the failed stage and its failing checks, and `next_action` re-runs the failing checks alone. With `budgets.stages: skip`, a stage that would start after the trigger's budget is spent is skipped with the stages after it: each skipped check gets a `stage-budget-skipped` finding at `info`, the run gets a `stage-budget` finding at `error` (a `warning` when every skipped check is advisory), so the run fails, and `next_action` runs the skipped checks by name. The default, `budgets.stages: run`, starts every stage however long the earlier ones took. The report gains `stages`, one entry per declared stage with its `status` (`pass`, `warn`, `fail`, `skipped` or `empty`), `skipped_by`, `duration_ms` and `checks`, and each check's entry gains `stage`. A configuration without `stages` runs and reports exactly as before.
