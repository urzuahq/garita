---
default: minor
---

`garita run --trigger ci` with no `--base` stops with `not-run` when `origin/main` and `origin/master` both exist and name different commits, and asks for `--base`. Before, it could measure a change against a renamed default branch's old name, and judge it by that branch's old policy. Nothing changes when `--base` is given, when `origin/HEAD` names another branch, or at other triggers.
