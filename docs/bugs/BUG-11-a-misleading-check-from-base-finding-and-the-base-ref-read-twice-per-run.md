---
Stable-Id: 01MAD9WFMNQA304TN8NY0W55AW
Status: Fixed
Found-in: review of #90
Realized-by: code:rust/crates/garita-io/src/engine/checks.rs, code:rust/crates/garita-io/src/engine/scope.rs, code:rust/crates/garita-io/src/engine/risk.rs, test:rust/crates/garita-io/tests/engine/risk.rs, test:rust/crates/garita-io/src/engine/scope.rs
---
# 11 — A misleading check-from-base finding, and the base ref read twice per run

## What was wrong

Two follow-ups; neither changes gating.

1. **A misleading finding (low).** `from_base` → `differing` → `same` in `rust/crates/garita-io/src/engine/checks.rs` compares a merge-base-only check's trigger settings with the merge base's. Since #90, `policy()` in `session.rs` runs with the tip's trigger settings when a tip policy is in use. A change that copies the tip's `triggers` is then told it "edits its entry … the merge base's definition is used", though its edit matches what runs. The finding is info-level, so status is unaffected.
2. **The base ref is read twice per run.** `judge` resolves the base ref once (`git::tip_and_merge_base`), but `scope::resolve` → `scope::changed` calls `merge_base` again. If the ref moves between the two reads, the changed-files scope can be measured against a different merge base than the class was judged on. The tip-wins rule limits the effect.

## Why nothing caught it

#90 changed which config's triggers a run uses without updating the comparison, and no test moves the base ref mid-run.

## References

- Fixes: a check only the merge base requires counts as edited when its own entry differs, or when a setting it inherits (the trigger's settings and budget, `on_exceed`, `on_crash`, the timeout factor) is neither the merge base's nor the tip's. The run's scope is measured from the base ref the class was judged against, read once.
- Moved from GitHub issue #91 (decision 4455: work is tracked as records, not issues).

> **Revision log**
>
> | Date | Change | Class |
> |---|---|---|
> | 2026-12-21 | Filed, `Status: Open`, from issue #91. **Why:** decision 4455. | structural |
> | 2026-12-23 | `Status: Fixed`, with a test for each. Comparing with the tip alone would have told a change that edited nothing that it had, once the tip's triggers moved on; so matching either policy is enough. A later review found that `on_exceed` and the timeout were still compared with the merge base alone, as `on_crash` was; each setting is now compared with both, and tested. | evidence |
