---
default: patch
---

`garita policy` checks that the merge base is reachable from `--base` through hash-checked commits with one `git cat-file --batch` process, asking for a generation of commits at a time, instead of one process per commit. A branch whose merge base is thousands of commits behind `--base` now answers well inside the 10 second limit instead of running out of time as `not-run`. A missing or forged commit still makes the policy unreadable.
