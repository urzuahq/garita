---
default: patch
---

`garita run` reads the base ref once: the changed files are measured from the same merge base the risk class was judged on, even if the ref moves during the run. And `risk/check-from-base` no longer tells a change that copies the target branch's top-level settings (trigger settings and budgets, `on_exceed`, `on_crash`, the timeout factor) that it edits a check only the merge base requires.
