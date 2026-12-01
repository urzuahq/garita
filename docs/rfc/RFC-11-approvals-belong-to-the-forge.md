---
Stable-Id: 01M8SQ84T15M7CKDJG58GT00ME
Status: Draft
Date: 2026-12-01
Author: beauwilliams
---
# 11 — Approvals belong to the forge

## Summary

garita never counts approvals. The forge's required reviews do, set by rulesets or branch
protection on the target branch. garita's part is to say which change needs a person
(`needs_person`), to refuse to merge such a change itself, and to have `garita doctor` check that
the target branch really requires the reviews each class asks for.

Decided by the maintainer on 2026-12-01, in answer to "garita #83: who should count approvals,
garita or GitHub?": "c: GitHub counts" (decision 643). This record replaces the closed pull
request #83, a draft RFC-5 that was never merged, in which garita counted approvals from a file a
workflow wrote.

## Amends

- **RFC-3 §3, "Who may merge".** "garita cannot see who approves on the forge" stays true, and is
  now the design rather than a gap.
- **RFC-3 §6, `approved`.** It stays `null` in every report and means "garita does not count
  approvals". RFC-3's "RFC-5 is to make it the number of seats" points to the draft in #83, which
  was never merged; no record makes it a number.
- **RFC-3, Phases.** Checking approvals is no longer part of RFC-3's Phase 2. §3's doctor checks
  replace it.
- **RFC-3, Non-goals, "Verifying who approved a change on the forge".** It stays a non-goal for
  good. RFC-3's "RFC-5 is to decide how garita reads approvals" points to the draft in #83, which
  this record replaces.
- **RFC-9, "Decided so far" and References.** RFC-9's mentions of "RFC-5" point to the approvals
  record that was never merged (#83), which this record replaces. Its note that under that draft a
  missing approval would be information no longer applies: garita reports no missing approval.

## Motivation

#83 had garita count approvals from a file a target-branch workflow wrote, with its own rules for
who fills a seat. Six review rounds kept finding holes in that model: the change's author under a
second account, machine users the forge types as people, earlier pushers, approvals given before
the latest push, merge queues whose commit no reviewer saw. Each fix rebuilt a piece of what the
forge already enforces, outside the forge, where it is harder to get right and harder to audit.

The forge already counts. Its required reviews read CODEOWNERS from the base branch, dismiss stale
approvals, and can require approval of the most recent push. What it cannot know is which changes
garita's classes say need a person, and whether the rulesets match the classes. That is the gap
this record fills.

## Proposal

### 1. Counting

garita never counts approvals. The forge does, through settings on the target branch: CODEOWNERS,
required approving reviews, dismissal of stale reviews, and approval of the most recent push. The
forge reads CODEOWNERS from the base branch, so a change cannot edit its own reviewers.

`risk.approved` stays `null` and means "garita does not count approvals" (RFC-3 §6). No
`--approvals` flag is built, and garita reads no approvals file.

### 2. `needs_person`

garita reports `needs_person` from the policy it judges: the merge base's and the target tip's,
the stricter of the two (issues #85 and #87). That is garita's whole role in approvals: it says
which change needs a person, never whether one approved.

### 3. `garita doctor` checks the forge enforces it

For every class whose `approvals` is 1 or more, `doctor` checks that the target branch's rulesets
or branch protection require:

| Requirement | Finding when missing |
|---|---|
| a pull request before merging | `doctor/review-pr-not-required` |
| review from code owners | `doctor/review-codeowners-not-required` |
| dismissal of stale reviews on push | `doctor/review-stale-kept` |
| approval of the most recent push | `doctor/review-last-push-not-required` |
| a required approving review count of at least the largest `approvals` among those classes, or per-path `required_reviewers` rules that give each class's paths its count where the forge supports them | `doctor/review-count-low` |
| CODEOWNERS on the target branch covering every pattern of every such class, protected paths included | `doctor/codeowners-gap` |

It also reports drift between CODEOWNERS and the classes, such as an owned path no class that needs
a person matches, as `doctor/codeowners-drift`. These ids are garita's extended contract (RFC-1 §5),
not the shared contract.

`doctor` reads rulesets and branch protection through the forge's API, which needs a token with
read access to the repository's administration settings. When it has no token, or the API refuses
it, these checks fail closed: each is `not-run`, with a `doctor/rulesets-unreadable` finding that
says why. They are never reported as passing.

### 4. `garita merge`

`garita merge` still never merges a change that needs a person in `merge.mode: auto` or `admin`
(RFC-3 §3, "Who may merge"). In `status` mode it posts its status and leaves the merge to the
forge's review rules.

### 5. What the forge's review proves, and what it does not

A forge review proves that an account with the access the rules ask for approved the current head.
It does not prove the account is a person. Machine users, and agents acting under a person's
account, are the organization's to rule out, through the agents' App identity and its rulesets.
garita does not try.

### 6. Chat approvals and other evidence

An in-session chat approval (planned in a later record) can clear an agent's session gate only. It never fills
a forge review seat. Signed approvals that another tool's decider rule accepts in CI do not fill a
forge review seat either. On a code-owned path a forge review is still needed.

## Phases

- **Phase 1:** §3's ruleset and CODEOWNERS checks in `garita doctor`.
- **Phase 2:** whatever open question 1 decides.

## Open questions

1. **Needs with no static path.** Some changes need a person for reasons no CODEOWNERS pattern
   expresses: an escalation for weakened tests (RFC-7), a class garita cannot read, and a change
   with no merge base. The options:
   - (a) a required garita status that fails when such a need exists and none of the change's
     paths has a code owner, cleared only by a code owner using a ruleset bypass;
   - (b) generated CODEOWNERS entries for paths that can escalate, such as test globs;
   - (c) accept the gap and report it.

   While it is open, garita fails closed: the need is reported and the garita status fails.
2. **Per-path required reviewers.** Whether the forge's per-path `required_reviewers` rules are
   available on the plans of all five of the organization's repositories. Without them, one branch-wide count
   applies to every class.
3. **The kit's approvals file.** #83 cited agent-cli-kit RFC-5, the approvals file (at commit
   ab3fc805). garita will not read it. Whether anyone else still needs it is open.

## Non-goals

- Counting approvals, reading reviews, or deciding who fills a seat.
- Deciding from an account's name or type that it is a person.
- Replacing the forge's branch protection or rulesets.

## References

- RFC-3 §3 ("Who may merge"), §5 and §6: classes, `approvals`, `needs_person`, `approved`, and
  `doctor`'s check of required statuses.
- RFC-1 §5 and §7: the extended contract, `garita doctor` and `garita merge`.
- RFC-7: escalation for weakened tests.
- RFC-9: `enforce: false`.
- Pull request #83 (https://github.com/urzuahq/garita/pull/83): the draft RFC-5 this record
  replaces, closed by decision 643.
- Issue #85 (https://github.com/urzuahq/garita/issues/85) and issue #87
  (https://github.com/urzuahq/garita/issues/87): no merge base, and the stricter of the merge
  base's and the tip's policy.
