---
Stable-Id: 01M8RDE7GV6YF2Y4KPVY2W6F84
Status: Done
Phase: 2
Track: rfc-9
Blocked-on: —
---
# 4 — RFC-9 §4: list garita's own protected paths

## What

Name `docs/rfc/**` and `.urzua/**` in the protected list RFC-9 §4 gives for garita's own configuration. Amends `docs/rfc/RFC-9-protected-by-default-specs-locks-and-test-infrastructure.md`; it is a guarded amendment.

## Why

garita's own `.garita/config.yaml` protects `docs/rfc/**` (maintainer decision 473, #74) and `.urzua/**` (#78), but RFC-9 §4 lists only `CHANGELOG.md` and the vendored contract files. The RFC does not describe the configuration it governs.

## Done means

- `docs/rfc/RFC-9-protected-by-default-specs-locks-and-test-infrastructure.md` §4 names `docs/rfc/**` and `.urzua/**` as paths garita's own configuration matches as `guarded`, not as `protected`; `grep -nE 'docs/rfc/\*\*|\.urzua/\*\*' docs/rfc/RFC-9-protected-by-default-specs-locks-and-test-infrastructure.md` finds both inside §4. — evidence: spec:docs/rfc/RFC-9-protected-by-default-specs-locks-and-test-infrastructure.md
- The §4 list names every entry of `risk.protected` in `.garita/config.yaml`. — evidence: spec:docs/rfc/RFC-9-protected-by-default-specs-locks-and-test-infrastructure.md

> **Revision log**
>
> | Date | Change | Class |
> |---|---|---|
> | 2026-12-01 | Filed | structural |
> | 2026-12-10 | Done means item 1 reworded: `docs/rfc/**` and `.urzua/**` are `guarded` by `match` rules since #152, not in `risk.protected` | structural |
> | 2026-12-10 | Done: RFC-9 §4 now names all 21 entries of `risk.protected` and says `docs/rfc/**` and `.urzua/**` are `guarded` by `match` rules, not protected. Both items cite the amended file. | evidence |
