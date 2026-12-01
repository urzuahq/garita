---
Stable-Id: 01M8STP0NQA5FJNYGERCTJVZYW
Status: Planned
Phase: 1
Track: rfc-11
Blocked-on: maintainer merge of RFC-11 (#89)
---
# 12 — Phase 1: doctor ruleset and CODEOWNERS checks

## What

Build RFC-11's `garita doctor` findings: read the target branch's rulesets, branch protection and CODEOWNERS, and report where the forge does not enforce what the classes that need a person ask for.

## Why

The maintainer said on 2026-12-01: "in terms of the plan, I think everything looks good ... Yeah, I'm happy with the direction of everything." The approved plan has GitHub as the approvals ledger, and garita as the control plane that says which change needs a person. Decision 643 ("c: GitHub counts") and decision 784 both rest on the forge's rules being set the way the policy assumes; `doctor` is the check that they are, so garita never has to count approvals itself. Without these findings a policy can ask for a person that no ruleset requires.

## Done means

- `garita doctor` reads the `risk` section at the target branch's tip and reports each finding in RFC-11 §3's table by its id, from `doctor/review-pr-not-required` to `doctor/rules-editable-by-app`, with a test for each that fails first, then passes, against a recorded response.
- An unreadable source is `doctor/rulesets-unreadable` at `error`, never a pass, and the run's other checks still report.
- CODEOWNERS is read as GitHub reads it (the last matching line wins; no `[ ]` ranges, no `!` negation, no escaped `#`), and tests cover `doctor/codeowners-gap`, `doctor/codeowners-ignored`, `doctor/codeowners-unprotected` and `doctor/codeowners-drift`, including a later line that removes ownership.
- A class with `approvals` of 2 or more is `doctor/review-count-low` at `error` while RFC-11 open question 2 is open.
- Severity follows RFC-11: `error` under `enforce: true`, `warning` under `enforce: false`, except where the table says always `error`.
- `garita describe` and `garita contract-check` list the new finding ids as extended contract.

> **Revision log**
>
> | Date | Change | Class |
> |---|---|---|
> | 2026-12-01 | Filed | structural |
