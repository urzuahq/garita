---
default: patch
---

A required check skipped for no input by the merge base's definition meets its class.

When the merge base's policy is readable and its own definition of a required `{files}` check selects none of the paths the class was matched on, such as a docs-only change under a policy that requires a Rust check, the check's `no-input` skip now meets the class: `risk.met` is `true` and `risk.reached` counts it. Those paths are every one the change touches against the merge base, including deleted and typechanged paths and both sides of a rename, so a change that deletes or renames away a covered file, or turns it into a symlink, does not meet. Its entry in `risk.required` keeps the status `skipped` and gains `met_by: "no-input"`, so a consumer can tell it from a check that ran and passed. While the class is observed, the `risk` finding no longer names such a check as `skipped`. Any other skip, such as `demoted` or a stage skip, a check without `{files}` whose partition roots match no directory, a `no-input` skip while the merge base's policy is unreadable, and a skip under `--files`, still leaves the class unmet.
