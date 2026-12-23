---
Stable-Id: 01MAHQ4GJBNCFTCYE568PW9Y6W
Status: Fixed
Found-in: a review of `publish-release.yml` after 0.6.4 waited on a macOS runner
Realized-by: code:.github/workflows/publish-release.yml, code:knope.toml
---
# 14 — A release is public before its archives exist

## What was wrong

`publish-release.yml` ran `verify`, then `release`, then `build`, then `upload`. `knope release` published the GitHub release and its tag in the second job, and the archives were attached in the last. A macOS build that got no runner, or any failed build or upload, left a public release with no archives. `releases/latest` would point at it, so `scripts/install.sh` without `--version` would fail for everyone until someone repaired it.

It has not happened in garita. The 0.6.4 run came close: its macOS test got no runner on its first two attempts (run 51137491816), and the macOS build after the tag needs the same kind of runner.

## Why nothing caught it

`verify` tests macOS before the tag, which made the later macOS build look covered. The check that the release carries both archives ran after the release was public.

## Fix

Both archives are built from the merge commit before anything is released. `knope.toml` lists them as assets, so knope 0.23 creates a draft, uploads them and publishes last; publishing creates the tag. A failed build leaves no tag and no release, and re-running the failed jobs continues from there. If an upload fails, a draft is left that only maintainers see: delete it before re-running, since knope would create a second.

RFC-4 §4 gave the old order and is amended with the fix.

## References

- RFC-4 §4 and §5; the check `the release is public and carries exactly the expected archives`.

> **Revision log**
>
> | Date | Change | Class |
> |---|---|---|
> | 2026-12-23 | Filed, `Status: Open`, with the fix in the same pull request. It is Fixed once a release has published through it. | structural |
> | 2026-12-23 | `Status: Fixed`: v0.6.5 is the first release through the new order (run 51377585418). Its macOS build got no runner on the first attempt, and nothing was tagged or published. On the third attempt both archives were uploaded by 17:14:30 UTC and the release was published at 17:14:32. | evidence |
