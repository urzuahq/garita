---
Stable-Id: 01M8STP06SZK1PQR5Z0YPW4321
Status: Planned
Phase: 1
Track: rfc-11
Blocked-on: MILE-6 (RFC-11 amended for decision 784)
---
# 11 — Phase 1: `garita/needs-person` poster reading GitHub approvals

## What

Build the poster of the required `garita/needs-person` status, covering RFC-11 §6 with decision 784's reading of GitHub's computed approvals, and answer RFC-11 open question 5: who posts it. The status covers only needs with no static path (RFC-11 §6) and content-based needs. A need with a static path is the forge's required reviews, and garita counts nothing there.

## Why

The maintainer said on 2026-12-01: "in terms of the plan, I think everything looks good ... Yeah, I'm happy with the direction of everything." The approved plan has CI, pre-commit and the harness all calling garita, with GitHub as the approvals ledger. Decision 784 amends decision 643: garita is the one reader of GitHub's computed approvals (current at the head, stale ones dismissed, excluding the author and the last pusher) for content-based needs, and urzua emits "needs group X" and stops judging approvers. The poster is where that reading becomes a status the forge can require. A status is only as strong as the credentials that can post it, so open question 5 (which App posts, where its key lives, and that the job runs no code from the head) has to be answered before Phase 1 is done.

## Done means

- The poster runs on `pull_request_review` as well as on push to the head and to the target, and a test shows a review that is submitted, dismissed or edited re-judges the status.
- The status is `success` only when every need it covers is met: a need with no static path as RFC-11 §6 settles it, and a "needs group X" need by approvals GitHub reports as current at the head, from members of X, excluding the author and the last pusher. A test shows a change whose only need has a static path (a code-owned path) is not judged by approvals: the poster does not read them for it.
- A test that fails first, then passes, shows each of these keeps the status failing: a stale approval, an approval from the author, an approval from the last pusher, and an approval from an account outside X.
- The posting job runs no code from the head, reads the change's paths from git, and takes the base and target branch from its own configuration, never the triggering run's payload; a test shows a payload that names another branch changes nothing.
- RFC-11 open question 5 is answered in the record, with the App, the environment that holds its key, the branch policy on that environment, and how a merge-queue commit gets the status; `garita doctor`'s `doctor/status-unpinned` check, and the verification of who posts, belong to this milestone and to no other: it verifies what it can and reports the rest as `doctor/status-unpinned` at `error`.

> **Revision log**
>
> | Date | Change | Class |
> |---|---|---|
> | 2026-12-01 | Filed | structural |
