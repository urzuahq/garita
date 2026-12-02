---
Stable-Id: 01M8RDE23ZPSEXFZJVJFR6VRR8
Status: Planned
Phase: 1
Track: rfc-10
---
# 1 — RFC-10 refactor for the prover

## What

RFC-10's Phase 1 as amended: the exhaustive `cargo test` suites for the glob matcher and harnesses (i) and (ii), with their broken twins and covers, then harness (iii) in its Phase 2. Decision 581 moved the evidence from Kani proofs to exhaustive tests, and decision 928 dropped Kani. Realizes `docs/rfc/RFC-10-a-bounded-model-checking-pilot-on-garita-core.md`.

## Why

Maintainer decision 446 chose "refactor for the prover". Kani 0.68's heap model cannot finish proofs over `Vec` and `String`: a concrete match took 42 s.

The go/no-go spike on 2026-12-01, reported to the maintainer with decision 581, was NO-GO. The byte matcher matched the current one on 2M random pairs, and concrete proofs fell to about 1 s. But symbolic inputs at pattern ≤ 3 bytes by path ≤ 3 bytes did not finish in 590 s, because CBMC's loop unrolling was the cost, not the heap. The refactor alone does not deliver the proofs. Decision 581 chose exhaustive tests plus small Kani harnesses. Decision 928, on 2026-12-02, dropped Kani: it reported no defect, its finished harnesses duplicated the tests, and a Kani run stalled the development machine.

## Done means

- The RFC-10 amendment for the chosen path is merged: `docs/rfc/RFC-10-a-bounded-model-checking-pilot-on-garita-core.md` names the path, and `git log -- docs/rfc/RFC-10-a-bounded-model-checking-pilot-on-garita-core.md` shows the merged amendment.
- The tests that amendment names exist under `rust/crates/garita-core/`, and `cargo test -p garita-core`, run from `rust/`, passes with every twin failing on its property and every cover reached.

> **Revision log**
>
> | Date | Change | Class |
> |---|---|---|
> | 2026-12-01 | Filed | structural |
> | 2026-12-02 | Kani dropped (decision 928): exhaustive tests only | structural |
