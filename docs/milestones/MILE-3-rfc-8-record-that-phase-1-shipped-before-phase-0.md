---
Stable-Id: 01M8RDE72CQMG4BV6PGK3TM77C
Status: Planned
Phase: 0
Track: rfc-8
Blocked-on: —
---
# 3 — RFC-8: record that phase 1 shipped before phase 0

## What

Record in RFC-8 the order in which its phases merged. RFC-8 orders Phase 0 (builtins run) first, but Phase 1 (the regenerated check, #72) merged before it. Phase 0 has since merged as #76 (d02de85).

## Why

Maintainer decision 445 merged RFC-8 Phase 1 ahead of Phase 0. RFC-8's text still says Phase 0 comes first, so the record disagrees with the history until it is amended. Amends `docs/rfc/RFC-8-a-regenerate-and-diff-check.md`; it is a guarded amendment the maintainer merges.

## Done means

- `docs/rfc/RFC-8-a-regenerate-and-diff-check.md`, in its Phases section, states that Phase 1 merged before Phase 0 and cites maintainer decision 445; `grep -n "445" docs/rfc/RFC-8-a-regenerate-and-diff-check.md` finds the line.
- The same section names #72 and #76 as the pull requests that delivered Phase 1 and Phase 0.

> **Revision log**
>
> | Date | Change | Class |
> |---|---|---|
> | 2026-12-01 | Filed | structural |
