---
Stable-Id: 01M9XHFK0SF06W1WDX6WSGWV0P
Status: Done
Phase: 1
Track: rfc-13
Implements: RFC-13
Depends-on: MILE-14
---
# 15 — Phase 1: garita judge reaches urzua through urzua judge

## What

Build RFC-13 §2's switch: with urzua 0.4.28 or later whose `describe` lists `judge`, the native urzua session check sends one RFC-7 judge query to `urzua judge` and takes urzua's verdict into garita's own. Older urzua keeps `urzua check --stdin-path`.

## Why

Decision 3885, from the maintainer on 2026-12-15, accepts urzua's ADR-109: the agent harness moves out of urzua and calls `garita judge` for one verdict. For that verdict to cover what urzua's editor hook refuses, its guardrails included and not only its check findings, garita has to take urzua's own verdict. urzua's harness extraction plan names this step 1g, 2026-12-18 to 12-22. urzua 0.4.28 ships `urzua judge` (urzua's MILE-431).

## Done means

- With an urzua at 0.4.28 or later whose `describe` lists `judge`, the native urzua check runs `urzua judge` once with every path that is the check's. The query is an RFC-7 judge query with `base` set to the full commit id of the fetched target ref (decision 3958), `person` null, and each path's bytes in standard base64. A test with a stand-in urzua shows the query it received. A test against a real urzua shows that a gate removed from `.urzua/config.yaml` in the work tree still refuses. — evidence: test:rust/crates/garita-core/src/judge/tests.rs, test:rust/crates/garita-io/tests/engine/judge_native.rs
- urzua's `verdict.kind`, read with its exit code, decides those paths as the RFC-13 amendment (#195, merged as 61221d7) sets out for §2. `allow` with exit 0 allows unless a finding refuses, so a decider finding refuses under urzua's `allow`. `refuse` with exit 1 refuses with each of urzua's `reasons` as a cause under `urzua/<rule>`. `ask` with exit 1 is `refuse` in Phase 1, with each of urzua's `why` entries as a cause. garita's `whom` and `why` are not taken from urzua's verdict. Each case has a test. — evidence: test:rust/crates/garita-core/src/judge/tests.rs, test:rust/crates/garita-io/tests/engine/judge_native.rs
- A `kind` that disagrees with the exit code decides by the stricter of the two, as that amendment sets out. A readable `refuse` or `ask` after exit 0 refuses as that verdict. `allow` after exit 1, or a report garita cannot read after exit 1, is `check-unreadable` at `error`, and `refuse` (RFC-13 §5). Each case has a test. — evidence: test:rust/crates/garita-core/src/judge/tests.rs, test:rust/crates/garita-io/tests/engine/judge_native.rs
- Exit 2 is `check-not-run`, a report garita cannot parse after exit 0 is `check-unreadable`, and a `kind` or `contract_version` major garita does not know after exit 0 is `check-unknown`. Each is a warning that decides nothing (RFC-13 §5), and each test names its rule. After exit 1, an unknown `kind` is `refuse`, since a non-zero exit never becomes a pass. A test shows that a record path in the urzua check's `globs` is then still refused by `garita/record-in-session`, because MILE-14 lifts that rule only for a run read whole. — evidence: test:rust/crates/garita-core/src/judge/tests.rs, test:rust/crates/garita-io/tests/engine/judge_native.rs
- With an urzua below 0.4.28, or one whose `describe` lists no `judge`, garita runs `urzua check --stdin-path` as before, under a test. — evidence: test:rust/crates/garita-io/tests/engine/judge_native.rs
- A test against a real urzua 0.4.28 refuses a gated status move with `urzua/status.decider-group-needed` and allows a prose edit to the same record. — evidence: test:rust/crates/garita-io/tests/engine/judge_native.rs

> **Revision log**
>
> | Date | Change | Class |
> |---|---|---|
> | 2026-12-15 | Filed, `Status: Planned`. **Why:** decision 3885 (ADR-109 accepted); the orchestrator asked for step 1g of urzua's harness extraction plan as its own milestone after MILE-14. | structural |
> | 2026-12-15 | The query's `base` is the target ref's commit, and a test shows that a gate removed in the work tree still applies. **Why:** the maintainer's decision 3958 on the status page: "sha: send the target ref's commit". | structural |
> | 2026-12-16 | `Status: InProgress`; the `Blocked-on` line is removed. **Why:** urzua v0.4.28 released with `urzua judge`; RFC-13 amendment merged as 61221d7. | structural |
> | 2026-12-16 | Done: built in #197, carried into main by #194 (733f6a5). Each item cites the test files that hold its tests. **Why:** #194 merged with every check green; the real-urzua tests ran against urzua 0.4.28. | evidence |
