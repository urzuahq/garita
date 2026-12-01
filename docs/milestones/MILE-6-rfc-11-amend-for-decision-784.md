---
Stable-Id: 01M8STNXH1HCAA8YCNSP9XVKD2
Status: Planned
Phase: 0
Track: rfc-11
Blocked-on: maintainer merge of #89 (the Draft RFC-11)
---
# 6 — RFC-11: amend for decision 784

## What

Amend the Draft RFC-11, "Approvals belong to the forge" (#89), so that garita is the one reader of GitHub's computed approvals for content-based needs: approvals current at the head commit, stale ones dismissed, excluding the change's author and the last pusher. urzua emits "needs group X" and stops judging approvers; garita reads what GitHub computed and decides whether group X is met.

## Why

The maintainer said on 2026-12-01: "in terms of the plan, I think everything looks good ... Yeah, I'm happy with the direction of everything." The plan they approved: agent-harness calls garita for one verdict, through adapters; urzua and the other tools sit behind garita; CI, pre-commit and the harness all call garita, and GitHub is the approvals ledger.

Decision 784 amends decision 643 ("c: GitHub counts"). RFC-11 as drafted says garita never counts approvals, reads no reviews and keeps `risk.approved` at `null`. A need that no CODEOWNERS line expresses, such as "this ADR needs the deciders group", has no forge rule to count it, so garita has to read what GitHub computes. It still counts nothing itself: GitHub's own exclusions and dismissals decide which approvals stand.

## Done means

- RFC-11 is merged to main with its Amends section naming decision 784 and its change to decision 643, and with §1 (Counting), §5 (What the forge's review proves) and Non-goals ("reading reviews") rewritten to say that garita reads GitHub's computed approvals for content-based needs and never counts them itself.
- RFC-11 states which approvals garita reads: current at the head commit, with stale ones dismissed, excluding the author and the last pusher; and that urzua's "needs group X" is met only by approvals from members of X as the forge reports them.
- RFC-11 §3's table requires dismissal of stale reviews (`doctor/review-stale-kept`) and approval of the most recent push (`doctor/review-last-push-not-required`) for every class that needs a person, because the reading in the bullet above holds only with both set.
- RFC-11 §6 names the `pull_request_review` trigger for the poster of `garita/needs-person`, so the status is re-judged when a review is submitted, dismissed or edited, not only on push.
- RFC-11's open questions are renumbered or amended so that no question still assumes "garita never reads approvals", and `urzua check` passes with the amendment merged.

> **Revision log**
>
> | Date | Change | Class |
> |---|---|---|
> | 2026-12-01 | Filed | structural |
