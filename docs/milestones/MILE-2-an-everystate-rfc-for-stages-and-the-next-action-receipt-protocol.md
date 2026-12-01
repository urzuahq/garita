---
Stable-Id: 01M8RDE6NF3ZYVXK8F6Z6B176F
Status: Planned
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

- An RFC file exists under `docs/rfc/` for stages and the next_action and receipt protocol, with Status Discussion or Accepted in its front matter, and it names the TLA+ spec's path.
- The TLA+ spec file at that path exists in the repository and states properties (1) and (2) above.
- A CI step runs `everystate conform` over garita's real run reports, and `.github/workflows/ci.yml` or `.github/workflows/checks.yml` names it.

> **Revision log**
>
> | Date | Change | Class |
> |---|---|---|
> | 2026-12-01 | Filed | structural |
