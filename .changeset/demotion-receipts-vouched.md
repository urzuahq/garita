---
default: patch
---

A receipt demotes a check only when git does not track it and it belongs to this repository's history: a receipt that records a commit must name HEAD or an ancestor of HEAD, and a `commit`-trigger receipt, which records none, must name a tree in this repository. A receipt that fails is not used, the check runs, and the run reports a `receipt-ignored` finding at `info` naming the receipt and why.
