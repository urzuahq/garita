---
default: patch
---

A receipt demotes a check only when it belongs to this repository's history. Git must track nothing under `.garita/receipts`, in any letter case. A receipt that records a commit must name HEAD or an ancestor of HEAD. A `commit`-trigger receipt records no commit, so it must name a tree in this repository other than the empty tree. A receipt that fails is not used: the check runs, and the run reports a `receipt-ignored` finding at `info` naming the receipt and why. Demotion therefore resets after a rebase or a branch switch that leaves the receipt's commit off HEAD's history, and after `git gc` prunes the trees that `commit`-trigger receipts name; both show as `receipt-ignored`. A check whose `on` lists `merge` after `ci` is still demoted at `ci`, under the same rules. Receipts are read only from `<root>/.garita/receipts` itself: when `.garita` or `receipts` is a link, nothing is listed or demoted.
