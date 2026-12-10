---
Stable-Id: 01M8RDE6NF3ZYVXK8F6Z6B176F
Status: Done
Phase: 0
Track: everystate
Blocked-on: MILE-1 (RFC-10 refactor for the prover), and maintainer decision 460, which said yes once the `class_of` core and harnesses (i) and (ii) of MILE-1 land
---
# 2 — An everystate RFC for stages and the next_action receipt protocol

## What

An RFC for the stage order and the next_action and receipt protocol, checked with everystate. It covers: (1) stage order, where a blocked stage never runs and never counts as met; (2) the next_action and receipt protocol, which always reaches a verdict and never passes with a required check unmet, with `everystate conform` run in CI over garita's real run reports. Optionally (3), policy read from the merge base as a PR's head moves. Builds on `docs/rfc/RFC-6-stages.md`.

## Why

Maintainer decision 460: "yes, after PR-B". The stage and receipt rules are safety properties that tests sample and a model checker can cover; writing them as a spec also pins down what the real run reports must satisfy.

## Done means

- An RFC file exists under `docs/rfc/` for stages and the next_action and receipt protocol, with Status Discussion or Accepted in its front matter, and it names the TLA+ spec's path. — evidence: spec:docs/rfc/RFC-15-stages-and-the-next-action-and-receipt-protocol-checked-with-everystate.md
- The TLA+ spec file at that path exists in the repository and states properties (1) and (2) above. — evidence: spec:specs/stages/GaritaStages.tla, spec:specs/stages/GaritaStages.cfg, code:scripts/stage-conform.sh
- A CI step runs `everystate conform` over garita's real run reports, and `.github/workflows/ci.yml` or `.github/workflows/checks.yml` names it. — evidence: code:.github/workflows/checks.yml, code:scripts/stage-conform.sh, code:scripts/stage-trace.py

> **Revision log**
>
> | Date | Change | Class |
> |---|---|---|
> | 2026-12-01 | Filed | structural |
> | 2026-12-10 | InProgress: RFC-15 (Draft) names `specs/stages/GaritaStages.tla`, which states property (1) as `BlockedStageNeverRuns`, `SkippedStageRanNothing`, `StoppedNeverMet` and `StoppedStaysStopped`, and property (2) as `ReachesVerdict`, `VerdictIsFinal`, `NeverPassesUnmet`, `ReceiptFollowsVerdict`, `NextActionOnlyOnBlock` and `NextActionNamesNoBlockedCheck`. `scripts/stage-conform.sh` model-checks it and runs `everystate conform` over 14 real run reports, all conforming, and 7 planted violations, all rejected. Writing it found BUG-5. The RFC's status and the CI step are left for the next change. Property (3) is left out, as RFC-15 open question 1. | evidence |
> | 2026-12-10 | Still InProgress: the `contract` job in `.github/workflows/checks.yml` builds everystate 0.4.5 from its crates.io archive, pinned by SHA-256, and runs `scripts/stage-conform.sh` against the garita it built, which runs `everystate conform` over the run reports. Property (3) stays out, as RFC-15 open question 1. BUG-5 is fixed by #172, and the corpus runs its demoted-requirement report and a `no-input` skip that does not count, both at `ci` under an enforced class; both conform. | evidence |
> | 2026-12-10 | RFC-15 stays Draft in this change, since a new record starts at Draft; it moves to Discussion in the next change, which closes this milestone | structural |
> | 2026-12-10 | Done: RFC-15 moves to Discussion and names the spec; the conform step merged in #170 (19cf959) | evidence |
