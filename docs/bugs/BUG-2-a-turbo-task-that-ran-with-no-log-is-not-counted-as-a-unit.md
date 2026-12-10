---
Stable-Id: 01M8RDE8QDB5NN4REM94PB4F1T
Status: Fixed
Found-in: post-merge review of #68
Realized-by: code:rust/crates/garita-io/src/engine/turbo.rs, test:rust/crates/garita-io/tests/engine/required_noop.rs, test:rust/crates/garita-io/tests/engine/stages.rs
---
# 2 — A turbo task that ran with no log is not counted as a unit

## What was wrong

`rust/crates/garita-io/src/engine/turbo.rs:80` drops every task with `logFile: null` and `execution.exitCode: 0`, so `judge.rs` never counts it as a unit. Take a required, enforced turbo check with two tasks: `a#lint` with `logFile: null` and exit 0, and `b#lint` with no execution record. The check fails with a `no-op` error. Under RFC-1 §5 and RFC-2 §5, `a` ran and was not a no-op, so `b` should get `empty-unit` and the class should be met. The behaviour is fail-closed, and main behaves the same way.

The review found two smaller points: the changeset `.changeset/required-no-op-whole-check.md`, as merged in #68 and since released in 0.3.0, did not say that a crashed or timed-out unit counts as a unit but never as a no-op (`crash` still fails a required check, so nothing passes that should not), and the test `stages::a_named_rerun_starts_its_stages_afresh` asserts a 2 s wall-clock trigger budget against a deliberately slow check, which failed once on a machine at load average 14.

## Why nothing caught it

No test pinned that a check where every task is exit 0 with no log passes (RFC-2 §5), and none built a check with one task that ran and one with no execution record. The flaky test relied on wall-clock time that a loaded machine does not keep.

## References

- https://github.com/urzuahq/garita/issues/71
- Fix from the issue: count tasks with `logFile: null` and exit 0 as clean units with no count, and add a test pinning that a check where every task is exit 0 with no log passes.
- RFC-1 §5 and RFC-2 §5.

> **Revision log**
>
> | Date | Change | Class |
> |---|---|---|
> | 2026-12-01 | Filed | structural |
> | 2026-12-10 | Fixed: a turbo task with no log and exit 0 is counted as a unit; pinned by two tests; the wall-clock budget in the stages test is widened; the crash/timeout rule is stated in the new changeset, the released one being immutable | structural |
