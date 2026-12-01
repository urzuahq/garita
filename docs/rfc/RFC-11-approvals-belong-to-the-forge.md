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

- **RFC-3 §3, "The policy is read from the merge base".** From Phase 1, with #87's fix (PR #90),
  `needs_person` comes from the stricter of the merge base's and the target tip's policy (§2).
- **RFC-3 §3, "A broken policy on the target branch has a way back".** "A person must approve it"
  becomes: the `garita/needs-person` status fails, and only a code owner's ruleset bypass clears it
  (§6).
- **RFC-3 §3, `author_counts`.** It is reported only. garita does not apply it; the forge's own
  exclusions apply instead: GitHub never counts the opener's approval, and last-push approval
  excludes the last pusher (§5).
- **RFC-3 §3, "Who may merge".** "garita cannot see who approves on the forge" stays true, and is
  now the design rather than a gap. In the table, `approvals: 1` is met by required code-owner
  review on owned paths; `approvals` of 2 or more needs a review count the forge enforces for
  those paths (§4).
- **RFC-3 §6, `approved`.** It stays `null` in every report and means "garita does not count
  approvals". RFC-3's "RFC-5 is to make it the number of seats" points to the draft in #83, which
  was never merged; no record makes it a number.
- **RFC-3, Non-goals, "Verifying who approved a change on the forge".** It stays a non-goal for
  good. RFC-3's "RFC-5 is to decide how garita reads approvals" points to the draft in #83, which
  this record replaces.
- **RFC-7, "Its findings do not block".** An escalation to a class that needs a person, on a change
  with no code-owned path, fails `garita/needs-person` (§6).
- **RFC-9 §1 and References.** RFC-9's mentions of "RFC-5" point to the approvals record that was
  never merged (#83), which this record replaces. §1's note that under that draft a missing
  approval would be information no longer applies: garita reports no missing approval.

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

garita reports `needs_person` from the policy it judges. Today that is the merge base's (RFC-3
§3). In Phase 1, with #87's fix (PR #90), it is the stricter of the merge base's and the target
tip's policy, and a change with no merge base has no class and needs a person (#85). That is
garita's whole role in approvals: it says which change needs a person, never whether one approved.

### 3. `garita doctor` checks the forge enforces it

**What it judges.** `doctor` reads the `risk` section at the target branch's tip, not the working
tree. The target branch is the configured base, or the forge's default branch when none is
configured. A class "needs a person" when its `approvals` is 1 or more.

**What it reads.** Rulesets and branch protection for the target branch, through the forge's API.
Only rulesets whose enforcement is `active` count; a rule found only in an `evaluate` or `disabled`
ruleset is `doctor/ruleset-not-active`.

**What it requires,** for the classes that need a person:

| Requirement | Finding when missing |
|---|---|
| a pull request before merging | `doctor/review-pr-not-required` |
| review from code owners | `doctor/review-codeowners-not-required` |
| dismissal of stale reviews on push | `doctor/review-stale-kept` |
| approval of the most recent push | `doctor/review-last-push-not-required` |
| a review count the forge enforces for every class with `approvals` of 2 or more (§4) | `doctor/review-count-low` |
| no bypass on the rules above: no bypass actor, and `enforce_admins` on in branch protection, except actors listed in `risk.people` | `doctor/review-bypassable` |
| CODEOWNERS covering every path of every such class (below) | `doctor/codeowners-gap` |
| no CODEOWNERS line the forge ignores | `doctor/codeowners-ignored` |
| the active CODEOWNERS file owned, and in a class that needs a person | `doctor/codeowners-unprotected` |
| every required garita status pinned to an App whose credentials agents don't hold (a ruleset's `integration_id`, or `app_id` in branch protection) | `doctor/status-unpinned` |
| Actions not allowed to approve pull requests (`can_approve_pull_request_reviews` false, from `GET /repos/{o}/{r}/actions/permissions/workflow`) | `doctor/actions-can-approve` |

It also reports an owned path that no class needing a person matches, as `doctor/codeowners-drift`.
`risk.people` is a list of account ids the repository names as people; it is read from the target
tip like the rest of the policy. These ids are garita's extended contract (RFC-1 §5), not the
shared contract.

**Coverage.** `doctor` evaluates CODEOWNERS the way GitHub does (the last matching line wins, and a
matching line with no owners removes ownership) against every tracked file at the target tip, and
against each class's patterns taken as literal paths. A path that a class needing a person matches
and that ends with no owner is a gap. A pattern `doctor` cannot decide is a gap. When the `default`
class needs a person, CODEOWNERS must have a `*` line with an owner. Lines that
`GET /repos/{o}/{r}/codeowners/errors?ref=<target>` returns are treated as absent.

**Severity and report shape.** A finding for a class with `enforce: true` is an `error`; for a class
with `enforce: false` it is a `warning`. A forge read that fails (no token, a token the API refuses,
or one source readable and another not, such as branch protection without organization rulesets)
is a `doctor/rulesets-unreadable` finding at `error` naming what could not be read. The checks that
need the missing source are not reported as passing. The run's other checks still report, so the
whole run is not `not-run`.

### 4. `approvals` and the review count

A branch-wide review count applies to every path, including those of classes with `approvals: 0`.
The preferred setup is a ruleset count of 0 with code-owner review required: owned paths then need
an owner's approval and other paths need none. Required code-owner review meets `approvals: 1`.
`approvals` of 2 or more needs per-path `required_reviewers` rules giving that class's paths its
count, where the forge offers them (open question 2), or a branch-wide count of at least that
number.

### 5. What the forge's review proves, and what it does not

A forge review proves that an account with the access the rules ask for approved the current head.
It does not prove:

- that the account is a person. A code owner, or a member of an owning team, that is the agents'
  App or a machine user fills a seat. Keeping those accounts out of CODEOWNERS and owning teams is
  the organization's job, through the agents' App identity and its rulesets.
- that the approver is not the change's author in every sense. The forge excludes the opener and,
  with last-push approval, the last pusher. An earlier pusher, the commit author and an author's
  second account can still approve.

garita does not try to close these.

### 6. Needs with no static path

Some changes need a person for reasons no CODEOWNERS line expresses: an escalation for weakened
tests (RFC-7), a class garita cannot read, and a change with no merge base. For these garita posts a
required status, `garita/needs-person`. While open question 1 is open, it fails whenever such a
need exists, whatever `enforce` says. Only a ruleset bypass that a code owner holds clears it; that
bypass sits on the ruleset requiring the status, not on the review rules in §3.

### 7. `garita merge`

No `garita merge` command exists yet; RFC-1 §7 plans it. When it is built, it refuses
`merge.mode: auto` and `admin` for any change that needs a person (RFC-3 §3, "Who may merge"), and
refuses both modes for every change until #87's stricter-of-two rule is in. In `status` mode it
posts its status and leaves the merge to the forge's review rules.

### 8. Chat approvals and other evidence

An in-session chat approval (planned in a later record) can clear an agent's session gate only. It
never fills a forge review seat. Signed approvals that another tool's decider rule accepts in CI do
not fill a forge review seat either. On a code-owned path a forge review is still needed.

## Phases

- **Phase 1:** #87's stricter-of-two rule (PR #90); §3's checks in `garita doctor`; §6's
  `garita/needs-person` status in its fail-closed form.
- **Phase 2:** whatever open question 1 decides.

## Open questions

1. **Needs with no static path.** The options for §6:
   - (a) the status fails only when such a need exists and none of the change's paths has a code
     owner, cleared by a code owner's ruleset bypass;
   - (b) generated CODEOWNERS entries for paths that can escalate, such as test globs;
   - (c) accept the gap and report it.

   Until it is answered, §6's fail-closed form holds.
2. **Per-path required reviewers.** Whether the forge's per-path `required_reviewers` rules are
   available on the plans of all five of the organization's repositories.
3. **CODEOWNERS in the protected set.** Whether `CODEOWNERS`, `.github/CODEOWNERS` and
   `docs/CODEOWNERS` join the built-in protected set (RFC-3 §3, RFC-9 §2), which this record
   prefers over `doctor/codeowners-unprotected` alone. It changes a decision RFC-9 records, so it
   is the maintainer's.
4. **The kit's approvals file.** #83 cited agent-cli-kit RFC-5, the approvals file (at commit
   ab3fc805). garita will not read it. Whether anyone else still needs it is open.

## Non-goals

- Counting approvals, reading reviews, or deciding who fills a seat.
- Deciding from an account's name or type that it is a person.
- Replacing the forge's branch protection or rulesets.

## References

- RFC-3 §3 ("Who may merge"), §5 and §6: classes, `approvals`, `needs_person`, `approved`, and
  `doctor`'s check of required statuses.
- RFC-1 §5 and §7: the extended contract, `garita doctor` and the planned `garita merge`.
- RFC-7: escalation for weakened tests.
- RFC-9 §1 and §2: `enforce: false` and the built-in protected set.
- Pull request #83 (https://github.com/urzuahq/garita/pull/83): the draft RFC-5 this record
  replaces, closed by decision 643.
- Issue #85 (https://github.com/urzuahq/garita/issues/85): no merge base.
- Issue #87 (https://github.com/urzuahq/garita/issues/87) and pull request #90
  (https://github.com/urzuahq/garita/pull/90): the stricter of the merge base's and the tip's
  policy.
