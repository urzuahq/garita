---
default: patch
---

The test-weakening pass no longer fetches missing objects in a partial clone: its `git diff` calls run with `GIT_NO_LAZY_FETCH=1`, so a changed test file whose blob is not local escalates as `test-weakening/unavailable` instead of starting a fetch that could outlive the pass's timeout. Git before 2.44 ignores the variable.
