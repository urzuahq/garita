---
Stable-Id: 01M9GQPF1157NQP7HK3TN45Z58
Status: Fixed
Found-in: RFC-15's `everystate conform` check of garita 0.5.1's run reports (MILE-2)
Realized-by: code:rust/crates/garita-io/src/engine/session.rs, test:rust/crates/garita-io/tests/engine/required_no_input.rs, test:rust/crates/garita-io/tests/engine/observed.rs, test:rust/crates/garita-io/tests/engine/base_checks.rs
---
# 5 — An enforced class's unmet requirement does not fail the run

## What was wrong

A run whose class is enforced can pass, exit 0, with `risk.met` false. A configuration with one
check, required by the default class, that goes over its budget under `budgets: { on_exceed: demote
}` and runs at `ci` and `merge`: the second `garita run --trigger ci` skips the check with a
`demoted` finding at `info`, reports `risk.met: false` and `risk.required[0].status: "skipped"`,
and its status is `pass`, with a `PASSED` receipt.

RFC-3 §3 says that missing a class's requirement is a `risk` finding at `error`. garita raises the
`risk` finding only for an observed class, at `info` (`missed` in
`rust/crates/garita-io/src/engine/session.rs`). For an enforced class it relies on the required
check's own status to fail the run, which works when the check failed or could not start and does
not when the check was skipped. A skip that does not count as met, such as a `no-input` skip under
an explicit `--files`, should take the same path; only the demotion case has been run.

## Why nothing caught it

`a_demoted_required_check_leaves_the_class_unmet` in
`rust/crates/garita-io/tests/engine/required_no_input.rs` asserts `met` and `reached` and not the
run's status, and `an_enforced_class_that_misses_a_requirement_reports_no_risk_finding` in
`rust/crates/garita-io/tests/engine/observed.rs` covers only a required check that failed, where
the check's own status fails the run. RFC-15's specification, `specs/stages/GaritaStages.tla`,
states the rule as `NeverPassesUnmet`, and conform rejects the report at its `Decide` observation.

## References

- RFC-3 §3 ("Missing a class's requirement is a `risk` finding at `error`") and §6 (`met`).
- RFC-15 §4 and open question 2: what `next_action` the fix should give.
- The fix: #172 (0d5c947).
- MILE-2.

> **Revision log**
>
> | Date | Change | Class |
> |---|---|---|
> | 2026-12-10 | Filed | structural |
> | 2026-12-10 | Fixed by #172: under an enforced class, each required check that ends without meeting it (demoted at `ci` or `merge`, a `no-input` skip that does not count, a crash under `on_crash: warn`, a failure, a `not-run`) gets a `risk` error naming it, so the run fails and `next_action` re-runs that check by name at the same trigger; a check demoted at `commit` or `push` is left to its later trigger. RFC-15's corpus runs the demoted and the `no-input` reports at `ci`, and both conform | structural |
