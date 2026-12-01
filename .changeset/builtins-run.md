---
default: minor
---

`clean-tree` and `test-weakening` checks run, and `garita doctor` no longer reports them as unsupported.

A `clean-tree` check fails when the working files are not the tree being judged: HEAD's at `push`, `ci` and `merge`, the index's at `commit`. Each path git reports as modified, deleted, changed in type, unmerged, or untracked and not ignored is a `clean-tree/dirty` finding at `error`, with `file` and `repro_argv`; a submodule with uncommitted changes counts. garita reads the tree into a new temporary index and runs `git status` against it with the filesystem monitor, untracked cache, `core.ignoreStat`, case folding, Unicode precomposition and sparse checkout turned off and `--ignore-submodules=none`, so no setting of the repository or bit of its index (`assume-unchanged`, `skip-worktree`) can hide a change, and neither the index nor the working tree is written. `.garita/receipts` is left out. When git reports nothing, every tree path must also be listed in its directory under exactly its own name; a filesystem that folds case or normalization so that two tree paths share a file, or a rename is hidden, makes the check `not-run`. The check runs after every other check of its stage, so a file a check writes there fails it. `examined.files` counts the tree's paths, and a check killed at its timeout is a `crash`.

A `test-weakening` check in `checks` runs the escalation's pass with the check's own `tests`, `expected`, `skip_markers` and `assertions`, against the merge base with `--base` (at `commit`, HEAD when no base ref is found), on HEAD or, at `commit`, the index. Its findings are the pass's, at `info`, carried by the check; `examined.files` counts the changed files it read, and when no path of the tree matches `tests` or `expected` it reports `no-op`. With no merge base it is `not-run`, a failure to read the diff is `not-run`, and running past its timeout is a `crash`. It decides nothing about the class. When the class requires either check, the merge base's definition is used.

`native` checks are still `not-run`, and `doctor/form-unsupported` now names only them.
