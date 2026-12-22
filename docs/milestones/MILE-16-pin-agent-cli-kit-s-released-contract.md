---
Stable-Id: 01MAD9WGJYWNSAGTPR5E4441H6
Status: Done
Phase: 0
Track: rfc-8
---
# 16 — Pin agent-cli-kit's released contract

## What

garita pins agent-cli-kit's released contract instead of a release candidate: it vendors the release's schemas and `VERSION`, drops `allow-prerelease: true` from `.github/workflows/checks.yml`, and `describe` declares that contract version. Realizes RFC-8 §6.

## Why

#136 pinned the contract to a release candidate because, under RFC-8 §6, the kit tags its release only after garita passes the candidate. agent-cli-kit v1.2.0 has since shipped (decision 2483, at d58c5a9, the commit garita passed as v1.2.0-rc.3), and contract 1.3 is in release candidates. The pin is still the candidate.

## Done means

- `rust/crates/garita-core/tests/contract/VERSION` names a released tag, not a release candidate, and the vendored schemas and `SHA256SUMS` match it. — evidence: code:rust/crates/garita-core/tests/contract/VERSION, code:rust/crates/garita-core/tests/contract/SHA256SUMS
- `.github/workflows/checks.yml` has no `allow-prerelease` line. — evidence: code:.github/workflows/checks.yml
- `describe` declares the vendored contract version, and `describe_declares_the_vendored_contract_version` passes. — evidence: code:rust/crates/garita-core/src/describe.rs, test:rust/crates/garita-core/tests/contract.rs

> **Revision log**
>
> | Date | Change | Class |
> |---|---|---|
> | 2026-12-21 | Filed, `Status: Planned`, from issue #145. **Why:** decision 4455. | structural |
> | 2026-12-22 | Done: the pin is agent-cli-kit v1.3.0 (6252d39), and `describe` declares contract 1.3. **Why:** v1.3.0 is released, so v1.2.0 is skipped; only `describe.schema.json` changed since v1.2.0-rc.3. | evidence |
