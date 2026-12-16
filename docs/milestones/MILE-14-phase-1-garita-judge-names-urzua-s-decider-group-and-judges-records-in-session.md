---
Stable-Id: 01M9X2WHYM841322HJAXNY87P6
Status: Done
Phase: 1
Track: rfc-13
Implements: RFC-13
Depends-on: MILE-10
---
# 14 — Phase 1: `garita judge` names urzua's decider group and judges records in session

## What

Finish the urzua adapter of RFC-13's `garita judge` for Phase 1. urzua's "needs decider group X" finding (RFC-13 §4) is named in the verdict's `refuse` cause. The refusal of every path inside the urzua check's `globs` in session (RFC-13, Phases; the `garita/record-in-session` cause from `record_cause` in `rust/crates/garita-core/src/judge.rs`) lifts once urzua reports that finding. This is the verdict urzua's harness calls through its JSON command line before it moves out of urzua.

## Why

Decision 3885, from the maintainer on 2026-12-15, accepts urzua's ADR-109: the harness moves out of urzua and calls garita for one verdict. The orchestrator puts this adapter on that move's critical path. MILE-10 shipped `garita judge` in garita 0.4.0. Since decision 1977, urzua runs against the work tree and reading at a commit is the hardened profile's concern (RFC-13, "Decided so far"). What Phase 1 still lacks is the finding: until urzua reports the decider a change needs, a record is not written in session (RFC-13, Phases). urzua's MILE-391 adds that finding.

## Done means

- urzua's `status.decider-group-needed` finding, whose `detail` carries `record`, `field`, `from` (omitted for a new record), `to`, `gate`, `group`, `logins` and `authority_rev`, is `refuse` (RFC-13 Phase 1) with a cause in `reasons` that names the group, under a test built on urzua's documented example. `whom` stays empty, since RFC-13 §6 fills it only for `ask`, which is Phase 2. A finding with no `logins` is `refuse` as well. — evidence: test:rust/crates/garita-core/src/judge/tests.rs, test:rust/crates/garita-io/tests/engine/judge_native.rs
- The refusal lifts only for an urzua at or above the first release that ships MILE-391's finding. That release is urzua 0.4.28, and garita compares it as a semantic version against the version it already reads from the tool's description. An unreadable or unparseable version keeps the refusal (next item). With such an urzua, a path inside the urzua check's `globs` is judged by urzua's report instead of `garita/record-in-session`. A test shows a record edit with no gated move is `allow`, and a gated move is `refuse` with its group named in the cause. — evidence: test:rust/crates/garita-core/src/judge/tests.rs, test:rust/crates/garita-io/tests/engine/judge_native.rs
- With an urzua below that version, or one whose version cannot be read, `garita/record-in-session` still refuses the path, under a test. — evidence: test:rust/crates/garita-io/tests/engine/judge_native.rs, test:rust/crates/garita-io/tests/engine/judge.rs

> **Revision log**
>
> | Date | Change | Class |
> |---|---|---|
> | 2026-12-15 | Filed, `Status: Planned`. **Why:** decision 3885 (ADR-109 accepted); the orchestrator asked for this adapter as P0, ranked after MILE-13. That is priority, not a dependency: neither needs the other built. | structural |
> | 2026-12-15 | `Status: InProgress`; the first item names urzua's rule `status.decider-group-needed` and its `detail` keys in place of a `diff.decider-required` finding. **Why:** urzua published MILE-391's finding shape (urzua docs/reference/check.md at f0c29428). | structural |
> | 2026-12-15 | The threshold is urzua 0.4.28, and `Blocked-on` is removed. **Why:** urzua released v0.4.28 with MILE-391 (its #867, 95f6488) in the tag. | structural |
> | 2026-12-16 | Done: built in #194 (733f6a5). Each item cites the test files that hold its tests. **Why:** #194 merged with every check green; its tests ran against a real urzua 0.4.28. | evidence |
