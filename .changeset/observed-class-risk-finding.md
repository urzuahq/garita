---
default: patch
---

An observed class that misses a requirement reports a `risk` finding.

While a class is observed (`enforce: false`) and `risk.met` is `false`, the run carries one run-level `risk` finding at `info` saying the class's required checks were not met, in the report and in the receipt. It names each required check that ran and did not pass, with its status: `fail` (a crashed or timed-out check counts as `fail`), `not-run`, or `skipped`, so a required check demoted at commit is named as `skipped`; a required check that the merge base's definition gave no file is met and is not named. The run's status and exit code do not change, and an enforced class, a `met` of `true` or `null`, and a repository without a `risk` policy emit no such finding.
