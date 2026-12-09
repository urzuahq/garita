---
Stable-Id: 01M8STNZ7YXJNT2M3SYYF91XG2
Status: Done
Phase: 1
Track: rfc-12
Blocked-on: MILE-7 (RFC-12 merged); for the folding bullet, the maintainer's acceptance of the RFC-3 and RFC-10 amendment in RFC-12 §3
---
# 9 — Phase 1: `garita policy` query

## What

Build the garita side of RFC-12 Phase 1: the read-only `garita policy` command, with the pins, the `mode` table (`refuse` and `allow` only), Unicode case folding and NFC in the matcher (§3) with RFC-10's harnesses and the `glob.rs` tests updated, garita's canonical path and link checks (§4), and the latency benchmark.

Out of scope here: RFC-12's migration steps 0 to 2 (each repository's policy naming the paths urzua gates, the harness client beside urzua's gate, and the parity fixture), which are the repositories' and urzua's side; the harness's own canonicalisation and its checks around the write (§4); and `ask` (Phase 3).

## Why

The maintainer said on 2026-12-01: "in terms of the plan, I think everything looks good ... Yeah, I'm happy with the direction of everything." The approved plan has CI, pre-commit and the agent harness all calling garita, so that the session gate and CI read one policy. Today the session gate is a path list in urzua's configuration and CI judges with garita's policy, so the two can disagree. Decision 785 (a) makes the harness seam explicit inside urzua now; this query is what the seam calls once the harness becomes a component of its own. Decision 643 leaves counting approvals to the forge, and decision 784 makes garita the reader of GitHub's computed approvals; this query reads no approvals. It answers "which path needs a person" and never "who approved".

## Done means

- Pins: `garita policy --git-dir --work-tree --root-id --base --path` reads the policy at the merge base and the tip through a private git dir, and a test that fails first, then passes, shows a changed `.garita/config.yaml` in the work tree changes no answer. — evidence: test:rust/crates/garita-io/tests/engine/policy.rs
- Mode table: rows 1 to 5 and row 7 of RFC-12's table each have a test that fails first, then passes. Row 6 (`ask`) is not built, and a test shows a class with `session: ask` is not honoured: a path that needs a person under it answers `refuse`. — evidence: test:rust/crates/garita-core/src/policy.rs, test:rust/crates/garita-io/tests/engine/policy.rs
- Folding: `garita-core`'s matcher judges a path exactly and folded, and combines the two per field; RFC-10's harnesses gain an upper-case letter and a property that the folded result never asks for less than the exact one; `glob.rs` tests cover `é` as a precomposed and a decomposed pair, U+212A KELVIN SIGN against `k`, and `ß` against `ss` and `SS`. — evidence: test:rust/crates/garita-core/src/risk.rs, test:rust/crates/garita-core/src/risk/exhaustive.rs, test:rust/crates/garita-core/src/glob.rs
- Links: a path with a symbolic link in any existing component, a file with more hard links than the paths asked for it, and a changed root identity are each `refuse`, under tests; and a `.git` segment in its HFS+, NTFS and 8.3 spellings is `refuse`. — evidence: test:rust/crates/garita-io/tests/engine/policy.rs
- Latency: a benchmark in the repository shows under 100 ms for 100 paths on a local repository, and the query stops at 10 s with `not-run`. — evidence: test:rust/crates/garita-io/tests/engine/policy.rs
- The `session` class key (`refuse` or `ask`, `refuse` when omitted) is added to the policy schema, and a test shows an unknown key in a class makes the policy unreadable, which answers `refuse`. — evidence: test:rust/crates/garita-core/src/config/tests.rs, test:rust/crates/garita-io/tests/engine/policy.rs
- `garita describe` declares the command safe, and `garita contract-check` passes. — evidence: test:rust/crates/garita-cli/tests/cli.rs, test:scripts/contract-check.sh

> **Revision log**
>
> | Date | Change | Class |
> |---|---|---|
> | 2026-12-01 | Filed | structural |
> | 2026-12-08 | Done: built in #104 (6d7b588), with the `garita policy` query, pins, mode table, links, latency and `session` key, and #114 (ac0ea3d), with case folding and NFC (RFC-12 §3); #112 moved the answer to agent-cli-kit RFC-7's shapes, so the mode table's `mode` is the per-path `kind`. Shipped in garita 0.4.0. Each item cites the test files holding the tests those pull requests list against it. | evidence |
