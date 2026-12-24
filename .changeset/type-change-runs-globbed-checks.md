---
default: patch
---

A check that declares `globs` and takes no `{files}` runs when the change only turns a file it covers into a symlink, or back, as it does for a deletion. Before, it was skipped with `no-input`. A check that takes `{files}` is still not given such a path, so a class that requires it stays unmet (RFC-3 §3).
