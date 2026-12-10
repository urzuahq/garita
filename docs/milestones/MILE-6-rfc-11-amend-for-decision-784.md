---
Stable-Id: 01M8STNXH1HCAA8YCNSP9XVKD2
Status: Done
Phase: 0
Track: rfc-11
---
# 6 — RFC-11: amend for decision 784

## What

Amend the Draft RFC-11, "Approvals belong to the forge" (#89), so that garita is the one reader of GitHub's computed approvals for content-based needs: approvals current at the head commit, stale ones dismissed, excluding the change's author, bots and the last pusher. urzua emits "needs group X" and stops judging approvers; garita reads what GitHub computed and decides whether group X is met.

## Why

The maintainer said on 2026-12-01: "in terms of the plan, I think everything looks good ... Yeah, I'm happy with the direction of everything." The plan they approved: agent-harness calls garita for one verdict, through adapters; urzua and the other tools sit behind garita; CI, pre-commit and the harness all call garita, and GitHub is the approvals ledger.

Decision 784 amends decision 643 ("c: GitHub counts"). RFC-11 as drafted says garita never counts approvals, reads no reviews and keeps `risk.approved` at `null`. A need that no CODEOWNERS line expresses, such as "this ADR needs the deciders group", has no forge rule to count it, so garita has to read what GitHub computes. It still counts nothing itself: GitHub's own exclusions and dismissals decide which approvals stand.

## Done means

- RFC-11 is merged to main with its Amends section naming decision 784 and its change to decision 643, and with §1 (Counting), §5 (What the forge's review proves) and Non-goals ("reading reviews") rewritten to say that garita reads GitHub's computed approvals for content-based needs and never counts them itself. — evidence: spec:docs/rfc/RFC-11-approvals-belong-to-the-forge.md
- RFC-11 states which approvals garita reads: current at the head commit, with stale ones dismissed, excluding the author, bots and the last pusher; and that urzua's "needs group X" is met only by approvals from members of X as the forge reports them. — evidence: spec:docs/rfc/RFC-11-approvals-belong-to-the-forge.md
- RFC-11 §6's "it fails whenever such a need exists" and open question 1 are amended so the status may pass when GitHub's approvals at the head meet group X (decision 784), and the sentence that only a ruleset bypass clears it is restated to match. — evidence: spec:docs/rfc/RFC-11-approvals-belong-to-the-forge.md
- The Amends entries that decision 784 contradicts are updated: RFC-3's Non-goal "Verifying who approved a change on the forge", which the record calls a non-goal for good; the entry that `approved` stays `null` in every report and means "garita does not count approvals"; and RFC-3 §3's "garita cannot see who approves on the forge", which the record calls the design. Each says what 784 changes, and whether RFC-3 is amended in the same record. — evidence: spec:docs/rfc/RFC-11-approvals-belong-to-the-forge.md
- RFC-11 §6 names the `pull_request_review` trigger for the poster of `garita/needs-person`, so the status is re-judged when a review is submitted, dismissed or edited, not only on push. — evidence: spec:docs/rfc/RFC-11-approvals-belong-to-the-forge.md
- No sentence of RFC-11 still says garita never reads or judges approvals: the Summary, §2's "never whether one approved", and the RFC-9 §1 entry in Amends are each corrected. — evidence: spec:docs/rfc/RFC-11-approvals-belong-to-the-forge.md
- RFC-11's open questions are amended in place so that none still assumes "garita never reads approvals"; the numbering stays as it is, and no question is renumbered, since other records cite them. `urzua check` passes with the amendment merged. — evidence: spec:docs/rfc/RFC-11-approvals-belong-to-the-forge.md
- RFC-11 §6 covers `OrganizationAdmin` alongside `risk.people`: which bypass actor types may clear `garita/needs-person` once it can pass on GitHub's approvals, and that `OrganizationAdmin` is matched by its type alone. — evidence: spec:docs/rfc/RFC-11-approvals-belong-to-the-forge.md
- RFC-11 states where each exclusion comes from: stale dismissal and approval of the most recent push come from GitHub's ruleset settings, and garita itself excludes the author, bots, the last pusher and the accounts that are not members of X, from GitHub's latest review per user at the head. — evidence: spec:docs/rfc/RFC-11-approvals-belong-to-the-forge.md

> **Revision log**
>
> | Date | Change | Class |
> |---|---|---|
> | 2026-12-01 | Filed | structural |
> | 2026-12-02 | Blocked-on dropped, since #89 merged; RFC-11 amended in place | structural |
> | 2026-12-10 | Done: delivered by #103 (a756e89); each item cites the record it amended | evidence |
