---
default: patch
---

Adding `if False:`, `if 0:`, `while False:` or `while 0:` (parentheses allowed) to a Python test file is now `test-weakening/skip-added`. Wrapping a test's assertions in a block that never runs left a test that passes and checks nothing, and the re-indented assertions read as unchanged whitespace. A block that can run, such as `with` or `for`, stays quiet.
