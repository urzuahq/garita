---
default: major
---

#### A `ci` run that passed under 0.6 can stop and ask for `--base` under 0.7.

`garita run --trigger ci` with no `--base` stops with `not-run` (exit 2) when `origin/main` and `origin/master` both exist and name different commits. Before, it could measure a change against a renamed default branch's old name, and judge it by that branch's old policy. If your CI stops here, pass `--base origin/<target branch>`, or delete the old branch. Nothing changes when `--base` is given, when `origin/HEAD` names another branch, or at other triggers.
