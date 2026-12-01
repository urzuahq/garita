---
Stable-Id: 01M8RDE7GV6YF2Y4KPVY2W6F84
Status: Planned
Phase: 2
Track: rfc-9
Blocked-on: —
---
# 4 — RFC-9 §4: name docs/rfc/ in the protected list

## What

Name `docs/rfc/**` in the protected list RFC-9 §4 gives for garita's own configuration. Amends `docs/rfc/RFC-9-protected-by-default-specs-locks-and-test-infrastructure.md`; it is a guarded amendment.

## Why

garita's own `.garita/config.yaml` protects `docs/rfc/**` (maintainer decision 473, #74), but RFC-9 §4 lists only `CHANGELOG.md` and the vendored contract files. The RFC does not describe the configuration it governs.

## Done means

- `docs/rfc/RFC-9-protected-by-default-specs-locks-and-test-infrastructure.md` §4 lists `docs/rfc/**` among garita's own protected paths; `grep -n 'docs/rfc/\*\*' docs/rfc/RFC-9-protected-by-default-specs-locks-and-test-infrastructure.md` finds it inside §4.
- The §4 list matches the `protected` list in `.garita/config.yaml`.

> **Revision log**
>
> | Date | Change | Class |
> |---|---|---|
> | 2026-12-01 | Filed | structural |
