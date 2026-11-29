---
Stable-Id: 01M8M0YHMGA95XT4QQ113Z85FS
Status: Draft
Date: 2026-11-29
Author: beauwilliams
---
# 7 — A check that refuses weakened tests

## Summary

A change can make its tests pass by making them test less: deleting a test, marking it skipped, or
removing an assertion. This RFC adds a builtin check, `test-weakening`, that reads the diff against
the merge base over the paths a `tests` list names and reports each of those three things. It runs
no test. It is deterministic and line-based, so it is a System 0 check (RFC-3 §2) that costs
milliseconds, and it runs in the first stage (RFC-6).

Its findings do not block. A finding raises the change's risk class through a new
`risk.escalate` rule, read from the merge base like the rest of `risk` (RFC-3 §3), so a change that
weakens a test is routed to a person, and the change cannot remove its own escalation. garita does
not judge whether the weakening was right. A person does.

This needs garita to run builtin checks, which it does not do today (§6).

## Motivation

**Weakening a test is the cheapest way to make it pass.** A published account of a large
agent-written migration found more than a hundred weakened assertions in ported tests, and an
agent fix that matched outputs the cheapest way. Nothing in the gate failed: every check that ran
passed, because the checks had been made to ask less. A gate that only runs the tests cannot see
this, because the weakened tests are the ones it runs.

**It is a System 0 question.** RFC-3's first question about a test is whether it exists. Whether a
change deleted a test, skipped it or took out an assertion is answered from the diff alone, with
no model and no run. It belongs at the bottom of the systems, where it is cheap enough to run at
every trigger.

**garita's own history shows why it must route and not block.** Legitimate changes edit
assertions and expected output all the time. In this repository:

- #23 (garita describes its commands and follows the run profile) removed or edited 31 assertion
  lines in the CLI and engine tests (`rust/crates/garita-cli/tests`, `rust/crates/garita-io/tests/engine`);
- #24 and #27, conforming to agent CLI contract 1.1 and 1.1.0-rc.4, edited 9 and 7;
- #25 (reports name paths relative to the repository) rewrote the expected messages in three
  run-report examples under `rust/crates/garita-core/tests/contract/examples`, the expected output
  the contract tests compare against.

Each was a contract change whose tests had to change with it. A check that blocked on an edited
assertion would have blocked all four, and the first fix an agent reaches for would be to turn the
check off. A check that sends each to a person costs a review and keeps the line where the
weakening of a test is decided by someone who can see why.

## Proposal

### 1. Configuration

```yaml
stages: [guard, static, test]

checks:
  test-weakening:
    builtin: test-weakening
    stage: guard
    tests: ["**/tests/**", "**/*_test.rs", "**/*.test.{ts,tsx,js}", "**/test_*.py"]
    expected: ["**/tests/contract/examples/**", "**/__snapshots__/**", "**/golden/**"]
    skip_markers: ["#[cfg(any())]"]          # added to the defaults
    assertions: ['\bensure!\(']               # added to the defaults
    on: [commit, push, ci, merge]

risk:
  classes:
    - { name: routine,  approvals: 0 }
    - { name: standard, approvals: 0 }
    - { name: guarded,  approvals: 1 }
  escalate:
    - { rule: test-weakening, class: guarded }
```

- **`tests`** is a list of globs, in garita's glob syntax, naming the files the check reads. It is
  required: a `test-weakening` check without it is a configuration error, since what counts as a
  test is the repository's.
- **`expected`** is an optional list of globs naming expected-output files: golden files,
  snapshots, contract examples. In those files every removed or edited line counts as an edited
  assertion (§2).
- **`skip_markers`** and **`assertions`** add patterns to the defaults (§3). Nothing removes a
  default; a repository that needs to is asking for a different check.
- A pattern is a regular expression with no backreferences and no look-around, so matching takes
  time linear in the line. A pattern that does not compile is a configuration error with the path
  of its key.
- Today a `builtin` check takes no input keys (`config/parse.rs` rejects `globs` and `parser` on
  one). Each builtin gains the keys this record and RFC-8 give it, and only those; any other key is
  still an error.

### 2. What it reads and what it reports

The check reads `git diff --no-renames --ignore-space-change` between the merge base and what the
trigger judges: the commit at `push`, `ci` and `merge`, and the working tree's staged files at
`commit`, as RFC-1 §3's `staged` scope reads them. The base ref is chosen as RFC-1 §2 says. Only
files whose old or new path matches `tests` or `expected` are read.

- **No rename detection.** A renamed test file shows as a deleted file and an added one. The
  deletion is reported, so a person sees the rename; a test that was dropped on the way through a
  rename is not hidden by it.
- **Whitespace changes are not edits.** Re-indenting an assertion is not reported.
- **Line-based, on purpose.** The check does not parse any language. It is the same on every
  machine and needs no toolchain, and every finding points at a line a reader can open.

It reports four rules, each a finding at `warning` with `file` and, where there is one, `line` on
the merge base's side of the diff:

| Rule | Raised when |
|---|---|
| `test-weakening/deleted-file` | A file matching `tests` or `expected` is deleted |
| `test-weakening/deleted-test` | A test definition is removed and not added back under the same name in the same file (§3) |
| `test-weakening/skip-added` | An added line matches a skip marker |
| `test-weakening/assertion-removed` | A removed line matches an assertion pattern, or any line is removed from a file matching `expected` |

"Removed or edited" is one rule because the diff cannot tell them apart: an edited assertion is a
removed line and an added one, and the added one may assert less. A finding's message quotes the
removed line, so a reader sees what was there.

The check's status is `warn` when it has findings and `pass` when it has none. Its `examined` is
the number of files it read; a change that touches no test file is `no-input` (RFC-1 §3), which is
not a finding against the change.

**When there is no merge base** (a shallow clone, no base ref), there is no diff to read. The check
reports `test-weakening/no-base` at `warning` and escalates as if it had found a weakening: garita
fails closed on routing even where it cannot judge.

### 3. The default patterns

| Language | Test definitions | Skip markers | Assertions |
|---|---|---|---|
| Rust | `#[test]`, `#[tokio::test]` attribute lines, counted per file | `#[ignore` | `assert!(`, `assert_eq!(`, `assert_ne!(`, `assert_matches!(`, `debug_assert` |
| JavaScript and TypeScript | `it(`, `test(` with a string name | `.skip(`, `xit(`, `xdescribe(`, `it.todo(`, `test.todo(` | `expect(`, `assert(`, `assert.` |
| Python | `def test_<name>` | `@pytest.mark.skip`, `@pytest.mark.xfail`, `@unittest.skip` | `assert `, `self.assert`, `pytest.raises(` |

A Rust test attribute carries no name on its line, so for Rust the check compares the number of
test attributes removed from a file with the number added, and reports each one short. A
JavaScript or Python definition carries its name, so a test renamed in place is a deleted test
and an added one, and is reported.

### 4. Escalation

`risk.escalate` is a list of rules, each `{ rule, class }`. `rule` is a rule id or the source part
of one: `test-weakening` matches every `test-weakening/` rule, and `test-weakening/skip-added`
matches only that one. `class` names a declared class.

- **The escalated class is a floor.** The change's class is the higher of the class its paths match
  (RFC-3 §3) and the class of every escalation rule that matched a finding. An escalation never
  lowers a class.
- **Read from the merge base.** `escalate` is part of the `risk` section, which is read from the
  target branch (RFC-3 §3). So is the definition of every check an escalation rule names: its
  `tests`, `expected` and patterns. A change cannot delete a test and, in the same change, narrow
  `tests` or drop the rule that would have caught it. Its edit to `.garita/config.yaml` is in any
  case a protected path.
- **An escalation needs its check.** A rule naming a source that no check of the merge base's
  configuration produces is a configuration error, so an escalation cannot quietly match nothing.

The `risk` key (RFC-3 §6) shows the escalation in `matched_by`, beside the paths:

```json
{
  "risk": {
    "class": "guarded", "source": "escalated", "needs_person": true,
    "matched_by": [
      { "rule": "test-weakening/assertion-removed", "check": "test-weakening",
        "path": "rust/crates/garita-io/tests/engine/risk.rs", "line": 88,
        "pattern": "test-weakening", "class": "guarded" }
    ]
  }
}
```

- An escalation's entry carries `rule`, `check` and `line` beside `path`, `pattern` and `class`;
  `pattern` is the escalation rule's `rule`. A path's entry is unchanged.
- `source` gains `escalated`, for a class an escalation set higher than the paths alone would have.
  It stays `matched` when a path already set the same class.
- `garita risk` (RFC-3 §6) runs the builtin checks an escalation names, since they read only git
  and the configuration, and still runs no configured command and writes nothing.

### 5. What it does not do

- It does not decide whether a weakening is legitimate. A golden-file update after a contract
  change and a deleted test that was hiding a bug look the same to it, and both go to a person.
- It does not block. A repository that wants a weakened test to block sets `approvals` on the
  escalated class and `enforce: true`, and the person is the gate.
- It does not run tests, measure coverage or compare test counts from a test run.

### 6. Running builtin checks

garita parses `builtin:` checks but does not run them. `select.rs` turns any `builtin` or `native`
check into `not-run` ("the … form is not supported by this version of garita"), and `garita doctor`
reports `doctor/form-unsupported`: "this version of garita does not run a `native` or `builtin`
check". So `clean-tree`, the one builtin RFC-1 names, is parsed and never executed.

A builtin runs inside garita, with no subprocess, under the same budget, timeout and report entry
as any check. Its `command` in the receipt is `builtin: <name>`, as `declared_command` already
writes it. Running builtins is this record's Phase 0, and `clean-tree` is executed in the same
phase, since it is the smallest builtin and the one RFC-1 already relies on.

## Phases

- **Phase 0: builtin execution.** `select.rs` runs a `builtin` check instead of answering
  `not-run`, `doctor` stops reporting it as unsupported, and `clean-tree` runs. Done when a
  configuration with `clean-tree` passes on a clean tree and fails on a dirty one through
  `garita run`.
- **Phase 1:** `test-weakening` with `tests`, `expected`, the default patterns and the four rules;
  `risk.escalate`; the `escalated` source and the escalation's `matched_by` entry. Done when the
  diff of #23 against its merge base escalates to the escalated class in a test, and a diff that
  only adds tests does not.
- **Later:** more languages' defaults, from a recorded diff of each, as RFC-2 writes each adapter
  against a recorded run.

## Open questions

1. **Helpers that assert.** A Rust test can assert through a helper (`check_report(...)`), so
   removing the helper's call removes an assertion no default pattern sees. Should `assertions`
   default to including every call in a test file, at the cost of many more findings?
2. **Moving a test between files.** A test moved from one file to another is a deletion in one and
   an addition in the other. Should a definition removed from one file and added with the same name
   in another be quiet?
3. **An escalation per rule.** Should a skip marker and an edited golden file escalate to different
   classes by default in the template RFC-9 proposes?

## Non-goals

- Judging whether a test is right or what it does. Those are Systems 1 and 2 (RFC-3).
- Parsing any language's syntax.
- Blocking a change for weakening a test. The class decides who must look.

## References

- RFC-1 §2 (the base ref), §3 (the builtin form and the `staged` scope), §5 (findings and rule ids).
- RFC-3 §2 (System 0), §3 (the policy read from the merge base, protected paths) and §6 (the `risk`
  key, `matched_by`, `garita risk`).
- RFC-6: stages, whose first stage this check runs in.
- RFC-9: the template whose classes an escalation names.
- `rust/crates/garita-io/src/engine/select.rs` and `rust/crates/garita-io/src/doctor.rs`: where a
  builtin check is answered `not-run` today.
