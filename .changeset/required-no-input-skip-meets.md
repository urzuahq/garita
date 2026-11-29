---
default: patch
---

A required check skipped for no input by the merge base's definition meets its class.

When the merge base's policy is readable and its own definition of a required `{files}` check selects no file for the change, such as a docs-only change under a policy that requires a Rust check, the check's `no-input` skip now meets the class: `risk.met` is `true` and `risk.reached` counts it. Its entry in `risk.required` keeps the status `skipped` and gains `met_by: "no-input"`, so a consumer can tell it from a check that ran and passed. While the class is observed, the `risk` finding no longer names such a check as `skipped`. Any other skip, such as `demoted`, a check without `{files}` whose partition roots match no directory, a `no-input` skip while the merge base's policy is unreadable, a skip under `--files`, and a skip where git names a changed or staged path the definition selects but the working tree lacks, still leaves the class unmet.
