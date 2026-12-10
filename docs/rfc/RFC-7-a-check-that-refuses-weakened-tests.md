---
Stable-Id: 01M8M0YHMGA95XT4QQ113Z85FS
Status: Accepted
Date: 2026-11-29
Accepted-on: 2026-11-29
Author: beauwilliams
---
# 7 — A check that refuses weakened tests

> **Accepted, 2026-11-29.** The maintainer accepted this record, in answer to "Mark garita's
> RFCs 6-10 Accepted?": "accept all five now" (decision 388).

## Summary

A change can make its tests pass by making them test less: deleting a test, marking it skipped, or
removing an assertion. This RFC adds a builtin, `test-weakening`, that reads the diff against the
merge base over the paths a `tests` list names and reports each of those three things. It runs no
test. It is deterministic and line-based, so it is System 0 work (RFC-3 §2) that costs
milliseconds.

Its findings do not block. They raise the change's risk class through a new `risk.escalate` rule.
The escalation is part of the policy and is read from the merge base, settings and all, and it
runs while garita judges the class, before any check, so nothing in the head's configuration can
skip, soften or reorder it. When it cannot run, the change escalates anyway. garita does not judge
whether a weakening was right. A person does.

This needs garita to run builtins, which it does not do today (§7).

## Amends

- **RFC-3 §3.** A class is set from the paths a change touches and, through `escalate`, from what
  its diff contains. RFC-3 says a class is matched from paths alone.
- **RFC-3 §6.** The `risk` key gains `source: escalated` and an escalation's entry in `matched_by`
  (`rule`, `line`). Both are garita's extended contract (RFC-1 §5), not the shared contract.
- **RFC-1 §3.** "The one builtin is `clean-tree`" becomes a list: `clean-tree`, `test-weakening`,
  and RFC-8's `regenerated` if it is accepted.

## Motivation

**Weakening a test is the cheapest way to make it pass.** A gate that runs the tests cannot see a
test that was made to ask less, because the weakened test is the one it runs and it passes. An
agent asked to make a failing suite green has three edits that always work: delete the test, skip
it, or loosen what it asserts. Each is a few lines of diff, and each is visible in the diff alone.

**It is a System 0 question.** RFC-3's first question about a test is whether it exists. Whether a
change deleted a test, skipped it or took out an assertion is answered from the diff, with no model
and no run. It belongs at the bottom of the systems, cheap enough for every trigger.

**garita's own history shows why it must route and not block.** Legitimate changes edit assertions
and expected output all the time. Counting the removed diff lines that contain an assertion macro
call (`assert!(`, `assert_eq!(` and the like) under `rust/crates/garita-cli/tests` and
`rust/crates/garita-io/tests/engine`:

- #23 (garita describes its commands and follows the run profile) removed or edited 29;
- #24 and #27, conforming to agent CLI contract 1.1 and 1.1.0-rc.4, removed or edited 9 and 7;
- #25 (reports name paths relative to the repository) rewrote the expected messages in three
  run-report examples under `rust/crates/garita-core/tests/contract/examples`, the expected output
  the contract tests compare against.

Each was a contract change whose tests had to change with it. A check that blocked on an edited
assertion would have blocked all four, and the first fix an agent reaches for would be to turn the
check off. A check that sends each to a person costs one review.

## Proposal

### 1. Configuration

```yaml
risk:
  classes:
    - { name: routine,  approvals: 0 }
    - { name: standard, approvals: 0 }
    - { name: guarded,  approvals: 1 }
  default: standard
  match:
    - { paths: ["docs/**", "**/*.md"], class: routine }
    - { paths: ["src/**", "tests/**"], class: standard }
  escalate:
    - rule: test-weakening
      class: guarded
      tests: ["**/tests/**", "**/*_test.rs", "**/*.test.{ts,tsx,js}", "**/test_*.py"]
      expected: ["**/tests/contract/examples/**", "**/__snapshots__/**"]
      skip_markers: ['#\[cfg\(any\(\)\)\]']
      assertions: ['\bensure!\(']
```

- **An escalation carries its own settings.** `tests`, `expected`, `skip_markers`, `assertions` and
  `timeout` are keys of the `escalate` entry, in the `risk` section. They are not read from any
  check in `checks`.
- **`rule`** names the builtin, optionally with one of its rule ids: `test-weakening` escalates on
  every finding, `test-weakening/skip-added` on that one alone.
- **`class`** names a declared class.
- **`tests`** is required: globs, in garita's glob syntax, naming the test files read.
- **`expected`** is optional: globs naming expected-output files (golden files, snapshots, contract
  examples). In those files every removed or edited line counts as an edited assertion.
- **`skip_markers`** and **`assertions`** add patterns to the defaults (§3). Nothing removes a
  default.
- **`timeout`** is how long the pass may take, 30 seconds when omitted.
- **Every pattern is a regular expression**, defaults and additions alike, matched against one line
  of the diff without its leading `+` or `-`. The syntax has no backreferences and no look-around,
  so matching is linear in the line. A pattern that does not compile is a configuration error with
  the path of its key.
- **Only pure builtins may escalate.** A pure builtin reads git objects and the configuration,
  runs no program but git, with the settings of §3, and writes nothing. `test-weakening` is pure. `clean-tree` reads the
  working tree and RFC-8's `regenerated` runs a generator, so neither may appear in `escalate`; a
  rule naming one is a configuration error.

A `test-weakening` entry may also appear in `checks`, with the escalation's keys except `timeout`,
to show the findings in the check list at a trigger. There is no per-check `timeout` key (RFC-8 §1
says the same of `regenerated`): as a check it times out as RFC-1 §4 says. That entry decides
nothing about the class. Its `on`, `stage`,
`budget`, `min_severity` and `advisory` apply to the report entry only.

### 2. The escalation pass

garita judges a change's class before it runs any check (`Session::run` calls `risk::judge` first,
`session.rs:113`). The escalation pass runs inside that judgement:

1. garita reads the `risk` section at the merge base, as RFC-3 §3 says.
2. For each `escalate` entry there, it runs the named builtin with that entry's settings on the
   head's diff against the merge base.
3. The class is the higher of the class the paths match and the class of every entry that matched
   a finding (§5). Then checks run.

Because the pass is part of the judgement, the class is final before the first check starts, and no
class has to be recomputed after a stage. Nothing in the head's configuration reaches it:

| A change tries | What happens |
|---|---|
| Removes or edits the `test-weakening` check, or sets its `min_severity`, `advisory`, `on`, `stage` or `budget` | Nothing: the pass does not read the head's checks |
| Narrows `tests` or drops the `escalate` entry in its own config | Nothing: the pass reads the merge base's `risk` section. The edit to `.garita/config.yaml` is a protected path in any case |
| Gets the check demoted, or runs `garita run <other-check>` | Nothing: the pass is not a check, so demotion and named runs do not select it. It runs whenever a class is judged, including under `garita risk` |
| Makes the pass crash or run past its timeout | It escalates, with `test-weakening/unavailable` |

**When there is no merge base, or its policy cannot be read,** no pass runs. `risk::judge`
returns before reading any `escalate` entry: the change has no class and needs a person
(`risk-unreadable`) when the head declares a policy, and there is no policy when it does not. That
is RFC-3 §3's way back, unchanged.

**When the pass fails after the policy is read** (a git command that fails, a blob that cannot be
read, the timeout, a panic inside garita), it reports `test-weakening/unavailable` and escalates as
if it had found a weakening. garita fails closed on routing where it cannot judge.

### 3. What it reads and the defaults

**The diff.** The pass compares the merge base with what garita judges, the same tree the class is
matched from (`git::touched_since`):

- at `push`, `ci` and `merge`, the head commit;
- at `commit`, the index (`git diff --cached`), as `touched_since` already does for the class.

RFC-1 §3's `staged` scope hands checks the working-tree copy of staged files and warns with
`partly-staged` when the two differ. The pass reads the index instead, because the class is judged
on the index, and a class and its escalation must judge the same change. RFC-8's `regenerated`
judges the index at `commit` for the same reason.

garita runs `git diff --no-renames --no-ext-diff --no-textconv --text`
over the files whose old or new path matches `tests` or `expected`, so an external diff driver or a
text conversion configured in the repository cannot change what the pass sees. It first runs
`git diff --numstat --no-renames --no-ext-diff --no-textconv` over the same files; a file git
reports as binary, by its content or by an attribute, gets `test-weakening/binary-changed`. A test
file changed in a form the pass cannot read is treated as weakened.

Attributes come from the working tree's `.gitattributes` files, `$GIT_DIR/info/attributes` and
`core.attributesFile`, not from the commits being compared. They can only escalate: a `-diff` or
`binary` attribute makes the file show as binary, which is `binary-changed`, and `--text` reads a
text file's content whatever its attributes say.

Every git command the pass runs adds `-c core.fsmonitor=false` to the settings `git::command`
already passes (`git.rs:41-64`), so git starts no filesystem monitor; `--no-ext-diff` and
`--no-textconv` turn off diff drivers and text conversion, and `--no-pager` the pager. The pass
reads git objects and runs no other program.

- **No rename detection.** A renamed test file shows as a deleted file and an added one. The
  deletion is reported, so a test dropped on the way through a rename is not hidden by it.
- **Whitespace changes are not edits.** The diff keeps whitespace, and the pass pairs a removed
  line with an added line of the same hunk that reads the same once each run of whitespace is one
  space, and reads neither. Re-indenting an assertion is not reported. Python is the exception for
  a test definition, because indentation is its scope: `def test_x` moved out of its class, or
  into an `if` or another function, is no longer the test that was collected. A Python test
  definition is paired by its name and its indentation, so re-indenting one reports
  `test-weakening/deleted-test`. A change of indent style across a whole file reports every test
  in it, and a person sees that it was one change.
- **Line-based, on purpose.** The pass parses no language. Every finding points at a line.

**Which defaults apply.** A file's extension picks its row: `.rs` is Rust; `.js`, `.jsx`, `.mjs`,
`.cjs`, `.ts`, `.tsx`, `.mts` and `.cts` are JavaScript and TypeScript; `.py` is Python. A file with
any other extension gets no default row: only `deleted-file`, `binary-changed`, the `expected` rule
and the repository's own `skip_markers` and `assertions`, which apply to every file `tests` matches.

**The default patterns**, as regular expressions:

- Rust
  - test definitions: `^\s*#\[(tokio::)?test\b`; every removed one is a deleted test (the attribute
    line has no name, so it cannot be paired with an added one);
  - skip markers: `#\[ignore\b`, `#\[cfg_attr\(.*\bignore\b`, `#\[should_panic\b`,
    `#\[cfg_attr\(.*\bshould_panic\b`, and `\b(todo|unimplemented)!\s*\(` added to a test file;
  - assertions: `\b(debug_)?assert(_eq|_ne|_matches)?!\s*\(`.
- JavaScript and TypeScript
  - test definitions: `(^|[^\w.$])(it|test)\s*\(\s*['"\x60]` with the name that follows, on a
    line that does not start with `^\s*(//|/\*)`: a test commented out is a test removed. A test
    inside a block comment whose opening `/*` is on an earlier line is not seen;
  - skip markers: `\.(skip|only|todo|fixme)\s*\(`, `(^|[^\w.$])(it|test)\.(failing|fails)\b`,
    `(^|[^\w.$])(xit|xdescribe|fit|fdescribe)\s*\(`;
  - assertions: `(^|[^\w.$])expect\s*\(`, `(^|[^\w.$])assert(\.\w+)?\s*\(`.
- Python
  - test definitions: `^\s*(async\s+)?def\s+(test_\w+)`;
  - skip markers: `@pytest\.mark\.(skip|skipif|xfail)\b`, `\bpytest\.(skip|xfail)\s*\(`,
    `@unittest\.(skip\w*|expectedFailure)\b`, `^\s*(if|while)\s*\(*\s*(False|0)\s*\)*\s*:`;
  - assertions: `^\s*assert\b`, `\bself\.assert\w+\s*\(`, `\bpytest\.raises\s*\(`.

The boundary `(^|[^\w.$])` keeps `it(` from matching `commit(` or `submit(`, and `it.fails` from
matching `latest.fails(`. `#[should_panic]`, `test.failing` and `it.fails` invert a test: it passes
only when its body fails, so the failure a change was meant to fix becomes the passing result. `.only(` is a skip
marker because focusing one test skips every other test in the file. `todo!()` added to a test
body turns the test into one that fails or is ignored by design.

`if False:` and its kin (`if 0:`, `while False:`, `while 0:`, with or without parentheses) are Python
skip markers because the block never runs: wrapping a test's assertions in one leaves a test that
passes and checks nothing. A whitespace-only re-indent of those assertions stays quiet (§3), so the
added header is the one finding. The pattern is anchored to the start of the line and ends at the
colon, so `if False_flag:`, `if not False:`, `if x == False:` and a string that contains the text do
not match; a chain such as `if False and x:` is out of scope. A block that can run, such as `with`,
`for` or `try`, is not a marker.

### 4. What it reports

Each finding is at `info`, with `file`, and `line` on the merge base's side where there is one. The
finding does not change the run's status: what it changes is the class (§5), and the class decides
what the change needs. So `garita risk` still answers `pass` with the class, as RFC-3 §6 says, and
`garita run`'s status comes from its checks:

| Rule | Raised when |
|---|---|
| `test-weakening/deleted-file` | A file matching `tests` or `expected` is deleted |
| `test-weakening/deleted-test` | A JavaScript or Python test definition is removed and not added back under the same name in the same file; every removed Rust test attribute line |
| `test-weakening/skip-added` | An added line matches a skip marker |
| `test-weakening/assertion-removed` | A removed line matches an assertion pattern, or any line is removed from a file matching `expected` |
| `test-weakening/binary-changed` | A file matching `tests` or `expected` changed and git reports it as binary |
| `test-weakening/unavailable` | The pass could not run (§2) |

"Removed or edited" is one rule because a line diff cannot tell them apart: an edited assertion is
a removed line and an added one, and the added one may assert less. The message quotes the removed
line.

The findings are run findings (RFC-1 §5) with no `check`, unless a `test-weakening` check in
`checks` also ran, in which case its entry carries the same findings. Counting removed Rust
attributes, not the net, means a deleted test is reported even when an unrelated test is added in
the same file; a test moved within a file is reported too, and a person sees that it moved.

This needs new plumbing: `risk::read`, behind `garita risk`, builds its report with
`Report::from_run` from at most one finding today (`judged.finding`, an `Option`). `Judged` carries
a list of findings instead.

**Rust tests inside source files.** A `#[cfg(test)]` module in a source file (`risk.rs:171` is one)
is not matched by the example's `tests` globs. A repository that keeps its unit tests inline adds
`src/**/*.rs` to `tests`, and the pass then reads the whole file: a removed `assert!` in non-test
code is reported too. The pass does not find the `#[cfg(test)]` region, since a line diff does not
carry the lines that open it; that is an open question.

### 5. The class

- **The escalated class is a floor.** The change's class is the higher of the paths' class and the
  class of every matching escalation. An escalation never lowers a class.
- **An escalation needs its builtin.** A rule naming no known builtin is a configuration error.

The `risk` key (RFC-3 §6) shows the escalation in `matched_by`, beside the paths:

```json
{
  "risk": {
    "class": "guarded", "source": "escalated", "needs_person": true,
    "matched_by": [
      { "rule": "test-weakening/assertion-removed",
        "path": "rust/crates/garita-io/tests/engine/risk.rs", "line": 88,
        "pattern": "test-weakening", "class": "guarded" }
    ]
  }
}
```

- An escalation's entry carries `rule` and `line` beside `path`, `pattern` and `class`; `pattern` is
  the escalation's `rule`. A path's entry is unchanged.
- `source` is `escalated` when an escalation set the class higher than the paths alone would have,
  and stays `matched` when a path already set the same class.

### 6. What it does not do

- It does not decide whether a weakening is legitimate. A golden-file update after a contract
  change and a deleted test that was hiding a bug look the same to it, and both go to a person.
- It does not block. A repository that wants a weakened test to block gives the escalated class
  `approvals` and `enforce: true`, and the person is the gate.
- It does not run tests, measure coverage or compare test counts from a run.

### 7. Running builtins

garita parses `builtin:` checks but does not run them. `select.rs:55-70` turns any `builtin` or
`native` check into `not-run` ("the … form is not supported by this version of garita"), and
`garita doctor` reports `doctor/form-unsupported` (`doctor.rs:222-225`). `clean-tree`, the one
builtin RFC-1 names, is parsed and never executed.

A builtin runs inside garita. It may run git, read-only, and nothing else. As a check it has the
budget and timeout of any check (RFC-1 §4: `timeout.factor` times its budget, else its trigger's,
else ten minutes); as an escalation pass it has its entry's `timeout`. Its command in the receipt
is `builtin: <name>`, as `declared_command` already writes it. Today `BUILTIN_FORBIDS`
(`config/parse.rs:49`) rejects `globs`, `parser`, `cwd` and the other input keys on a builtin; each
builtin gains the keys this record and RFC-8 give it, and only those.

`garita risk` is declared safe (RFC-3 §6). It runs the escalation pass, which only pure builtins can
be in. The pass runs git with the settings above and no other program, and writes nothing.

## Phases

- **Phase 0: builtins run.** `select.rs` runs a `builtin` check instead of answering `not-run`,
  `doctor` stops reporting it as unsupported, and `clean-tree` runs. Done when a configuration with
  `clean-tree` passes on a clean tree and fails on a dirty one through `garita run`.
- **Phase 1:** `risk.escalate` with `test-weakening`, the escalation pass inside the class
  judgement, the six rules, `source: escalated` and the escalation's `matched_by` entry. Done when
  the diff of #23 against its merge base escalates in a test, a diff that only adds tests does not,
  and a head config that drops the check or sets its `min_severity` still escalates.
- **Later:** more languages' defaults, each written against a recorded diff, as RFC-2 writes each
  adapter against a recorded run.

## Open questions

1. **Helpers that assert.** A Rust test can assert through a helper (`check_report(...)`), so
   removing the helper's call removes an assertion no default pattern sees. Should `assertions`
   default to every call in a test file, at the cost of many more findings?
2. **Moving a test between files.** A test moved from one file to another is a deletion in one and
   an addition in the other. Should a definition removed from one file and added under the same
   name in another be quiet?
3. **Inline test modules.** Should the pass find a Rust file's `#[cfg(test)]` region by reading the
   whole file at both commits, so only test code is read when `tests` names source files?
4. **An escalation per rule.** Should a skip marker and an edited golden file escalate to different
   classes in the template RFC-9 proposes?

## Non-goals

- Judging whether a test is right or what it does. Those are Systems 1 and 2 (RFC-3).
- Parsing any language's syntax.
- Blocking a change for weakening a test. The class decides who must look.

## References

- RFC-1 §2 (the base ref), §3 (the builtin form and the `staged` scope), §4 (timeouts), §5
  (findings, rule ids, the extended contract).
- RFC-3 §2 (System 0), §3 (the policy read from the merge base, protected paths, the way back) and
  §6 (the `risk` key, `matched_by`, `garita risk`).
- RFC-8: `regenerated`, which is not pure and so cannot escalate.
- RFC-9: the template whose classes an escalation names.
- `rust/crates/garita-io/src/engine/session.rs`, `engine/risk.rs` and `git.rs`
  (`touched_since`): where the class is judged today, and on which tree.
