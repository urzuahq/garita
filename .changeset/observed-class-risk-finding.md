---
default: patch
---

An observed class that misses a requirement reports a `risk` finding.

While a class is observed (`enforce: false`) and `risk.met` is `false`, the run carries one run-level `risk` finding at `info` naming the class and the required checks that failed, crashed or were not run, in the report and in the receipt. The run's status and exit code do not change, and an enforced class, a `met` of `true` or `null`, and a repository without a `risk` policy emit no such finding.
