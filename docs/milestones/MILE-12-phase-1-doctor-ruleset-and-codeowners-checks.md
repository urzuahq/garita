---
Stable-Id: 01M8STP0NQA5FJNYGERCTJVZYW
Status: Done
Phase: 1
Track: rfc-11
---
# 12 — Phase 1: doctor ruleset and CODEOWNERS checks

## What

Build RFC-11's `garita doctor` findings: read the target branch's rulesets, branch protection and CODEOWNERS, and report where the forge does not enforce what the classes that need a person ask for.

## Why

The maintainer said on 2026-12-01: "in terms of the plan, I think everything looks good ... Yeah, I'm happy with the direction of everything." The approved plan has GitHub as the approvals ledger, and garita as the control plane that says which change needs a person. Decision 643 ("c: GitHub counts") and decision 784 both rest on the forge's rules being set the way the policy assumes; `doctor` is the check that they are, so garita never has to count approvals itself. Without these findings a policy can ask for a person that no ruleset requires.

## Done means

- `garita doctor` reads the `risk` section at the target branch's tip and reports each finding in RFC-11 §3's table by its id, from `doctor/review-pr-not-required` to `doctor/rules-editable-by-app`, with a test for each that fails first, then passes, against a recorded response. `doctor/status-unpinned` and the verification of who posts `garita/needs-person` are MILE-13's and are not built here. — evidence: code:rust/crates/garita-core/src/forge.rs, code:rust/crates/garita-core/src/forge/github.rs, code:rust/crates/garita-io/src/forge.rs, test:rust/crates/garita-core/src/forge/tests.rs, test:rust/crates/garita-io/tests/engine/doctor.rs
- `doctor/base-not-default` (a `--base` that names a branch other than the default, a `warning`) and `doctor/ruleset-not-active` (a rule found only in an `evaluate` or `disabled` ruleset) are reported, each under a test. — evidence: code:rust/crates/garita-core/src/forge.rs, test:rust/crates/garita-core/src/forge/tests.rs, test:rust/crates/garita-io/tests/engine/doctor.rs
- The `risk.people` key is added to the policy schema, which rejects unknown keys today: it lists bypass actors as `{actor_type, actor_id}`, limited to `Team` and `OrganizationAdmin`, and is read from the target tip. A test shows `doctor/needs-person-not-required` passes only when every bypass actor of the ruleset that requires `garita/needs-person` is listed in it, and an empty or missing list accepts no bypass. — evidence: code:rust/crates/garita-core/src/config/parse.rs, test:rust/crates/garita-core/src/config/tests.rs, test:rust/crates/garita-core/src/forge/tests.rs
- An unreadable source is `doctor/rulesets-unreadable` at `error`, never a pass, and the run's other checks still report. — evidence: code:rust/crates/garita-core/src/forge/github.rs, code:rust/crates/garita-io/src/doctor.rs, test:rust/crates/garita-core/src/forge/tests.rs, test:rust/crates/garita-io/tests/engine/doctor.rs
- CODEOWNERS is read as GitHub reads it (the last matching line wins; no `[ ]` ranges, no `!` negation, no escaped `#`), and tests cover `doctor/codeowners-gap`, `doctor/codeowners-ignored`, `doctor/codeowners-unprotected` and `doctor/codeowners-drift`, including a later line that removes ownership. — evidence: code:rust/crates/garita-core/src/forge/codeowners.rs, test:rust/crates/garita-core/src/forge/tests.rs
- A class with `approvals` of 2 or more is `doctor/review-count-low` at `warning` while RFC-11 open question 2 is open (decision 1975). — evidence: code:rust/crates/garita-core/src/forge.rs, test:rust/crates/garita-core/src/forge/tests.rs
- Severity follows RFC-11: `error` under `enforce: true`, `warning` under `enforce: false`, except where RFC-11 §3 gives a level. — evidence: code:rust/crates/garita-core/src/forge.rs, test:rust/crates/garita-core/src/forge/tests.rs
- `garita describe` and `garita contract-check` list the new finding ids as extended contract. — evidence: code:rust/crates/garita-core/src/describe.rs, test:rust/crates/garita-core/tests/contract.rs, test:rust/crates/garita-io/tests/engine/doctor.rs

> **Revision log**
>
> | Date | Change | Class |
> |---|---|---|
> | 2026-12-01 | Filed | structural |
> | 2026-12-10 | Unblocked: MILE-6 is Done, and the maintainer confirmed `risk.people` (decision 2991). In progress | evidence |
> | 2026-12-10 | Done means follows RFC-11 as amended by decision 1975: `doctor/review-count-low` is a `warning`, and the levels RFC-11 §3 gives hold whatever `enforce` says | structural |
> | 2026-12-10 | Done: `risk.people` in the schema with decision 2991 recorded in RFC-11, and `garita doctor` reading rulesets, branch protection, CODEOWNERS and repository settings through `gh api`, each finding under a test against recorded GitHub answers. Where the build reads the records narrowly: the default branch is judged against the target tip's policy; CODEOWNERS coverage is decided from the patterns' text and a pair it cannot decide is a gap, so a later line with no owners or other owners that is not disjoint by literal prefix is a gap; drift is judged on the paths in the target tip's tree; `doctor/rules-editable-by-app` is checked only for an organization's repository | evidence |
