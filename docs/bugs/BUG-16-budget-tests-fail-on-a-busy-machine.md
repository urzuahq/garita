---
Stable-Id: 01MAJBP04QZSKQBR1FTRHFZDBP
Status: Fixed
Found-in: local test runs for #225
Realized-by: test:rust/crates/garita-io/tests/engine/budgets.rs
---
# 16 — Budget tests fail on a busy machine

## What was wrong

Several tests in `budgets.rs` run a script with a 150 ms budget and need its second run, which sleeps for nothing, to finish inside it. On a machine at a load of about 25 on 24 cores, starting the script alone sometimes took longer. Which tests failed changed from run to run.

## Why nothing caught it

They pass on an idle machine and on CI's runners. BUG-15 fixed the same kind of dependence in `glob.rs`, but no one looked for others.

## References

- Fix: the budget is 1 s and the slow run sleeps 1.3 s. garita measures a budget in wall-clock time by design, so unlike BUG-15's tests these cannot count CPU time.
- The other tight limits in the tests need a run to be too slow, which a busy machine does not break.

> **Revision log**
>
> | Date | Change | Class |
> |---|---|---|
> | 2026-12-23 | Filed and `Status: Fixed`. On one core shared with eight busy loops, 3 or 4 of the 22 tests failed in each of 3 runs before, and none in 4 runs after. The 22 tests take about 3 s. | evidence |
