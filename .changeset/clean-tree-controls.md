---
default: patch
---

`clean-tree` says how it found a `.gitignore` or `.gitattributes` the tree does not hold: listed by `git status` as ignored, or on disk and not listed. Before, it always said git reads the file to decide what to ignore, which is wrong for a `.gitattributes`. On a filesystem that folds case, one file now gives one finding instead of two.
