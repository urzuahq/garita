---
Stable-Id: 01M8STNYC6CWEC4XE67KM7THAV
Status: Done
Phase: 0
Track: rfc-12
---
# 7 — RFC-12: finish the in-session policy query record

## What

Take the Draft RFC-12, "An in-session policy query" (#93), to merged: every open question is answered or carried forward with a default that fails closed, and the record merges with Status Draft.

## Why

The maintainer said on 2026-12-01: "in terms of the plan, I think everything looks good ... Yeah, I'm happy with the direction of everything." The approved plan puts garita between the agent harness and the tools: one verdict, through adapters. The harness asks garita which paths need a person, so CI, pre-commit and the harness read one policy. Decision 785 (a) makes the harness seam explicit inside urzua now and moves it to its own component once garita's judge query is wired. RFC-12's `garita policy` is the first half of that query, and the `garita policy` milestone (MILE-9) cannot start until the record is merged.

RFC-12 has nine open questions, each with a fail-closed default. Several are the maintainer's to decide (case folding amends RFC-3 and RFC-10; an `ask` answer; Bash writes; the windows a hook leaves).

## Done means

- RFC-12 is merged to main with Status Draft, and `urzua check` passes. — evidence: spec:docs/rfc/RFC-12-an-in-session-policy-query.md
- Each of the nine open questions is either answered in the record, with the answer's date and the decision that gave it, or carried forward under an "Open" heading that states its fail-closed default and which phase it blocks. — evidence: spec:docs/rfc/RFC-12-an-in-session-policy-query.md
- The record's Amends section names the maintainer's acceptance of the matching change to RFC-3 and RFC-10 (§3), or states that it is still pending and which phase waits on it. — evidence: spec:docs/rfc/RFC-12-an-in-session-policy-query.md
- The record's References point to RFC-11 as merged (MILE-6) rather than to #89, if MILE-6 has landed by then. — evidence: spec:docs/rfc/RFC-12-an-in-session-policy-query.md

> **Revision log**
>
> | Date | Change | Class |
> |---|---|---|
> | 2026-12-01 | Filed | structural |
> | 2026-12-02 | Dropped Blocked-on: #93 merged; RFC-12 carries all nine open questions forward | structural |
> | 2026-12-10 | Done: delivered by #102 (2b90740); each item cites the record it amended | evidence |
