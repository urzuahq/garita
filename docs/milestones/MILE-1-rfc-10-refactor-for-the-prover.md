---
Stable-Id: 01M8RDE23ZPSEXFZJVJFR6VRR8
Status: Planned
Phase: 1
Track: rfc-10
Blocked-on: A follow-up maintainer decision on the RFC-10 path. A go/no-go spike on 2026-12-01 was NO-GO, so the plan below is paused until the maintainer chooses.
---
# 1 — RFC-10 refactor for the prover

## What

Rework garita-core so the Kani proofs RFC-10 describes can finish: a byte-based, allocation-free glob matcher (PR-A), an index-only `class_of` core (PR-B), and harness iii (PR-C). Realizes `docs/rfc/RFC-10-a-bounded-model-checking-pilot-on-garita-core.md`, Phase 1.

## Why

Maintainer decision 446 chose "refactor for the prover". Kani 0.68's heap model cannot finish proofs over `Vec` and `String`: a concrete match took 42 s.

The go/no-go spike on 2026-12-01 was NO-GO. The byte matcher matched the current one on 2M random pairs, and concrete proofs fell to about 1 s. But symbolic inputs at pattern ≤ 3 bytes by path ≤ 3 bytes did not finish in 590 s, because CBMC's loop unrolling was the cost, not the heap. The refactor alone does not deliver the proofs, so the path needs a new decision.

## Done means

- The RFC-10 amendment for the chosen path is merged: `docs/rfc/RFC-10-a-bounded-model-checking-pilot-on-garita-core.md` names the path, and `git log -- docs/rfc/RFC-10-a-bounded-model-checking-pilot-on-garita-core.md` shows the merged amendment.
- The harnesses or tests that amendment names exist under `rust/crates/garita-core/`, and `cargo kani -p garita-core`, run from `rust/`, reports every harness successful and every twin failing on its property, or the named tests pass under `cargo test -p garita-core`.

> **Revision log**
>
> | Date | Change | Class |
> |---|---|---|
> | 2026-12-01 | Filed | structural |
