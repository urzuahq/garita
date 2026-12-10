---
Stable-Id: 01M8STNYTSBBZSGJXG69WBFEN3
Status: Done
Phase: 0
Track: rfc-13
---
# 8 — RFC-13: finish the judge-a-proposed-edit record

## What

Take the Draft RFC-13, "Judging a proposed edit" (#95), to merged: urzua's answers to open questions (a) to (d) are folded into the record, and the record merges with Status Draft.

## Why

The maintainer said on 2026-12-01: "in terms of the plan, I think everything looks good ... Yeah, I'm happy with the direction of everything." The approved plan: agent-harness → garita (one verdict, adapters) → urzua and tools. RFC-13 is that shape for content: one `garita judge` call returns `allow`, `ask` or `refuse` for a proposed edit, and reaches urzua through an adapter. Decision 784 makes garita the one reader of GitHub's computed approvals for content-based needs, and urzua emits "needs group X" and stops judging approvers; RFC-13 §4 is where that "needs group X" finding becomes an `ask` or a `refuse`. Decision 785 (a) makes the harness seam explicit inside urzua now, and moves it to its own component once garita's judge query is wired.

Open questions (a) to (d) depend on urzua. urzua has answered (b) to (d) and part of (a): `--stdin-path` exists since 0.4.17; reading its configuration at a commit is still open. Until it is answered, RFC-13 makes every decider finding `refuse`.

## Done means

- urzua's answers to (a) to (d) are in the record, each with the date and who gave it, and each default that an answer replaces is removed or restated. Question (e), context from the work tree, is settled in the record by its stated default and needs no answer from urzua. — evidence: spec:docs/rfc/RFC-13-judging-a-proposed-edit.md
- RFC-13 §4 uses the finding shape from (b), and its Phase 1 text no longer lists (a) and (b) as unanswered. — evidence: spec:docs/rfc/RFC-13-judging-a-proposed-edit.md
- RFC-13 is merged to main with Status Draft, and `urzua check` passes. — evidence: spec:docs/rfc/RFC-13-judging-a-proposed-edit.md
- RFC-13's References point to RFC-12 and RFC-11 as merged (MILE-7, MILE-6), if both have landed by then. — evidence: spec:docs/rfc/RFC-13-judging-a-proposed-edit.md

> **Revision log**
>
> | Date | Change | Class |
> |---|---|---|
> | 2026-12-01 | Filed | structural |
> | 2026-12-02 | urzua's answers to (b) to (d) and the entry point of (a) folded into RFC-13; (e) settled by its default; configuration at a commit stays open with its fail-closed default | structural |
> | 2026-12-10 | Done: delivered by #101 (d6c2c6e); each item cites the record it amended | evidence |
