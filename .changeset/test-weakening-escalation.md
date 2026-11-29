---
default: minor
---

A change that weakens its tests escalates its risk class.

The `risk` section gains `escalate`, a list of entries that each name a pure builtin in `rule` and a declared `class`. The one builtin that may escalate is `test-weakening`, alone or with one of its rule ids, such as `test-weakening/skip-added`. An entry carries its own settings: `tests` (required globs naming the test files read), `expected` (globs naming golden files, snapshots and contract examples), `skip_markers` and `assertions` (regular expressions added to the defaults for Rust, JavaScript and TypeScript, and Python), and `timeout` (30 seconds when omitted). A pattern that does not compile, an unknown or impure builtin, and an unknown rule id are configuration errors.

While garita judges a change's class, it reads `escalate` from the merge base and runs each entry over the diff of HEAD against the merge base, or of the index at the commit trigger. Nothing in the head's configuration reaches the pass, so a change cannot drop, narrow or quiet it, and it runs on every run, named runs included, and under `garita risk`. Its findings are run findings at `info` with a file and line: `test-weakening/deleted-file`, `deleted-test`, `skip-added`, `assertion-removed`, `binary-changed`, and `unavailable` when the pass fails or runs past its timeout. They do not change the run's status. The class becomes the higher of the class the paths match and the class of every entry a finding matched; a pass that could not run escalates every entry. `risk.source` is `escalated` when an escalation set the class above the paths' class, and each finding that set the class joins `risk.matched_by` with its `rule`, `path`, `line`, the entry's rule as `pattern`, and `class`.

A `builtin: test-weakening` check in `checks` takes the same settings except `timeout`. Like every builtin check in this version it is not run, and it decides nothing about the class.
