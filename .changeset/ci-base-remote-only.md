---
default: major
---

A `ci` run that passed under 0.4 can be not-run under this release. At the `ci` trigger with no `--base`, garita measures the change only against `origin/HEAD`, `origin/main` or `origin/master`, never a local `main` or `master`, since a local branch in a CI job is whatever the job left behind. When the repository has a commit and none of those names one, the run is not-run with an environment error that says to pass `--base origin/<target branch>`; a checkout that fetches only the pull request's ref, with no `--base`, now stops there. The `commit` and `push` triggers, `garita merge` and `garita risk` still fall back on a local branch, and say so with a `base-local` finding at `info` naming the branch.
