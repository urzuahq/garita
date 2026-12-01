---
Stable-Id: 01M8ST7KNP2FZJH3N5FM8JW0H2
Status: Draft
Date: 2026-12-01
Author: beauwilliams
---
# 13 — Judging a proposed edit

## Summary

RFC-12 lets the agent harness ask, before a write, whether a path needs a person. It cannot ask
whether the content is acceptable: a record that breaks urzua's rules, or one only a decider group
may make, is written in session and refused only in CI. This RFC proposes:

1. **One command,** `garita judge`, that takes RFC-12's pins and the proposed content of each path,
   runs the policy query and the checks marked for the session, and answers with one verdict:
   `allow`, `ask{whom, why}` or `refuse{reasons}`, bound to each path and the sha256 of its content.
2. **Only fast, read-only checks run in session,** each with its own timeout: urzua by default, fast
   linters when a repository opts in, never tests or builds. They read the proposed content from
   the adapter's input, never from disk.
3. **urzua's "needs decider group X" becomes `ask` only for a person in X.** Otherwise it is
   `refuse`, and CI requires X through the forge's approvals (RFC-11 draft).
4. **Anything that fails is `refuse`.**

The shape is the maintainer's of 2026-12-01: the agent talks to the agent harness (`agent-harness`),
which keeps the session's state (hooks, guardrails, questions to the person, receipts); the harness
talks only to garita; garita is stateless, holds the policy and the adapters, gives one verdict, and
reaches urzua, tests and linters through its adapters.

## Amends

- **RFC-1 §3, a check's keys.** A check gains `session`: `true`, `false`, or `{ timeout: <dur> }`
  (§2). It is `true` for a `native: urzua` check and `false` for every other when omitted. `true`
  is an error on a check of kind `test` or `build`, on a check with `via`, and on one whose adapter
  takes no content input.
- **RFC-2 §1, the adapter interface.** An adapter gains an `input` part: whether it can judge
  content given as bytes, and how it passes them to the tool (§2). `identity` declares it.
- **RFC-1 §7, "Agent hook".** As RFC-12 amends it, with `garita judge` in place of `garita policy`
  for write tools that give the bytes before the write (§1).

This record builds on two drafts: RFC-12 (PR #93) for the pins, the mode table, binding and the
session answer, and RFC-11 (PR #89) for approvals on the forge. It changes neither.

## Motivation

**The path is half the question.** RFC-12 answers by path. urzua judges content: a record's links,
its status changes, the fields its type requires, and which decider group a change needs. Today an
agent learns these at commit or in CI, after the work is done and often after other work builds on
it.

**Two gates in one session disagree.** The harness can call urzua and garita separately, and then
it combines two verdicts, two timeouts and two failure modes by its own rules. With one call, the
combination is garita's, written once and tested, and every harness gets the same answer.

**A check that reads the file reads the wrong file.** Before a write, the bytes on disk are the old
ones. A check that reads the work tree judges what is there, not what is proposed, and a check run
after the write judges a file that is already in place.

## Proposal

### 1. The command

```
garita judge --git-dir <dir> --work-tree <dir> --root-id <dev>:<ino> --base <oid> \
  [--person <login>] --path <p> --content <file|-> [--path <p> --content <file|->]...
```

- **The pins** are RFC-12 §1's, with the same meaning, and garita checks them the same way.
- **`--path` and `--content` come in pairs.** `--content` names a file outside the work tree, or `-`
  for stdin, which at most one path may use. It holds the full file the write would leave; for an
  edit, the harness applies the edit first. A MultiEdit is one call with a pair per file. A path
  given twice, a `--path` without its `--content`, or content over 1 MiB for a path or 10 MiB in
  all, is `refuse` for every path (`bad-input`).
- **`--person`** is the forge login of the person attached to the session, from the harness's own
  configuration, read at session start and never from the repository. Without it, `ask` is
  `refuse` (RFC-12 open question 9).
- **It writes nothing**, keeps no state between calls and writes no receipt. The harness keeps its
  own. `describe` declares it safe.

**The verdict is the strictest of every source,** ordered `refuse` > `ask` > `allow`:

- each path's RFC-12 `mode`, from the policy at the merge base and the tip (RFC-12 §1);
- each session check (§2): a decider finding decides as §4 says, whatever its severity; any other
  finding at `error` is `refuse`; otherwise `allow`. Findings at `warning` and `info` are reported
  and decide nothing.

`ask.whom` is the union of the groups every `ask` needs, and `ask.why` lists each source. A
`refuse` lists every reason, not the first. Checks still run when a path's mode is `refuse`, so the
agent sees every problem at once; a path refused by RFC-12 rows 1 to 3 is passed to no check.

```json
{
  "schema_version": 1,
  "status": "pass",
  "judge": {
    "tip": "<commit>", "merge_base": "<commit>",
    "verdict": "ask",
    "whom": [ { "group": "deciders", "source": "urzua" } ],
    "why": [ { "path": "docs/adr/ADR-4-x.md", "check": "records", "rule": "urzua/needs-decider" } ],
    "reasons": [],
    "bound": [ { "path": "docs/adr/ADR-4-x.md", "sha256": "<hex>" } ],
    "paths": [ { "path": "docs/adr/ADR-4-x.md", "sha256": "<hex>", "mode": "allow",
                 "reason": "no-person-needed", "verdict": "ask" } ],
    "checks": [ { "name": "records", "status": "pass", "duration_ms": 180,
                  "findings": [ { "rule": "urzua/needs-decider", "severity": "error",
                                  "file": "docs/adr/ADR-4-x.md", "message": "…",
                                  "group": "deciders" } ] } ]
  }
}
```

- `verdict` is `allow`, `ask` or `refuse`. `whom` and `why` are empty unless it is `ask`;
  `reasons` is empty unless it is `refuse`. A path's own `mode` and `reason` are RFC-12's; its
  `verdict` is the strictest of its mode and its findings.
- A path-mode `ask` (RFC-12 row 6) adds `{ "group": null, "source": "policy" }`: any person attached
  to the session.
- **`bound`** is what an answer covers. The harness binds an `allow` or a person's answer to each
  path and its sha256, and checks the bytes written after the write, as RFC-12 §4 says. Different
  bytes need a new call.
- **Write tools that give no bytes first** (NotebookEdit, the `mcp__` tools) are judged as RFC-12 §4
  judges them: `garita policy` before, and `garita judge` with the bytes on disk after, where
  anything but `allow` stops the session.
- **Anything else is `refuse`**, for every path: a `status` other than `pass`, a `verdict` the
  client does not know, a path missing from `paths`, or no answer within its ceiling.

### 2. Which checks run in session

**Only checks with `session` set,** each with its own timeout:

```yaml
checks:
  records:
    native: urzua
    session: true                # the default for urzua
  lint:
    run: oxlint {files}
    parser: oxlint
    session: { timeout: 800ms }  # opt-in
  test:
    run: turbo test {affected}
    parser: vitest
    via: turbo                   # session: true is an error here
```

- **The default is urzua alone.** A repository with no check marked runs RFC-12's query and nothing
  else.
- **Fast linters are opt-in,** and only when their adapter takes content as input. Tests and builds
  never run in session: they need the whole tree, take longer than the budget, and run code the
  change wrote.
- **The policy that marks them is the one RFC-12 reads:** `.garita/config.yaml` at the merge base
  and the tip, combined. A check runs when either side marks it, with the shorter timeout. The work
  tree's configuration is never read, so the session cannot turn a check off.
- **A check's globs apply.** A check runs once per call, with every path that matches it, and the
  checks run in parallel. A check no path matches is skipped with `no-input`.

**The adapter's input.** For each path: the repo-relative path, the bytes, and the base oid. An
adapter passes them to the tool on stdin or through the tool's own content flag, never as a path in
the work tree, and never writes them to disk inside it.

- **Policy and authority come from the base.** The tool reads its own configuration (urzua's record
  types, decider groups and their members) at the merge base and the tip, as garita reads its own,
  never from the work tree. Otherwise the session could add itself to a group.
- **Other files are context.** A check that needs other files to judge one (a record's links) reads
  them from the work tree as it stands. That affects only the findings about the content, never who
  must answer, and CI judges the committed tree again.

### 3. Latency

- **Budget:** 2 s at p95 for up to 10 paths, on a local repository, measured in a benchmark beside
  RFC-12's 100 ms for the query.
- **Each check** stops at its `session.timeout`, 1.5 s when omitted.
- **The whole call** stops at 10 s and answers `not-run`, which the harness treats as `refuse`, well
  inside the harness's 120 s hook ceiling.

A check that times out is killed with its process group. Its findings so far are discarded.

### 4. urzua's "needs decider group X"

urzua reports that a change needs a decider group X (the finding's exact shape is open question b).

- **When `--person` is a member of X,** it becomes `ask{whom: X}`. The harness puts the question to
  that person through the host's prompt or question tool, and binds the answer to the path and the
  sha256, as RFC-12 §2 says.
- **Otherwise it is `refuse`,** with the reason `needs X`. The agent stops. In CI, X is required
  through the forge's approvals: GitHub is the approvals ledger, and garita is the one reader of
  what GitHub computes (RFC-11 draft, option b).
- **Membership** comes from the base's configuration (§2), checked against `--person`. When the
  finding names a group and garita cannot resolve its members, it is `refuse`.

The chat answer gates the session only (decision 643, as RFC-12 §2 holds it): it never counts as a
forge approval or fills a review seat, and garita neither reads nor records it.

### 5. Failure is `refuse`

Each of these makes the check's result `refuse` for every path it was given, with a reason naming
the check:

| Failure | Reason |
|---|---|
| The tool's binary is missing or cannot start | `check-missing` |
| It crashed, or was killed (RFC-2 §3) | `check-crashed` |
| It exceeded its timeout | `check-timeout` |
| Its output cannot be parsed, or it exited 2 (RFC-2 §6) | `check-unreadable` |
| A finding of a kind garita does not know, or a `contract_version` major it does not speak | `check-unknown` |

RFC-2 §3's `<tool>/unrecognized-output` finding, an `error`, refuses the same way. RFC-1's
`on_crash: warn` does not apply in session.

### 6. Contracts

The adapter input (a path, its proposed bytes and the base oid) and the verdict (`allow`, `ask`,
`refuse`, `whom`, `why`, `reasons`, `bound`) are proposed to agent-cli-kit, so a native tool can
take proposed content and a harness can read any judge's answer. The kit owns them; garita
implements them. Until the kit accepts them, they are garita's extended contract (RFC-1 §5).

## Phases

- **Phase 1:** `garita judge` with RFC-12's query and urzua, `allow` and `refuse` only: a decider
  finding is `refuse`. Needs answers to open questions (a) and (b), and RFC-12 Phase 1.
- **Phase 2:** `--person` and `ask` for decider findings, after RFC-12 Phase 3 builds the session
  answer.
- **Phase 3:** the `input` part for the built-in adapters whose tools take content without a file,
  each against a recorded run (RFC-2 §3), and opt-in `session` for them. Skipping urzua by path
  (open question d).

## Open questions

Each has a default that fails closed, which holds until it is answered. (a) to (d) wait on urzua.

- **(a) urzua's entry point.** How urzua judges a proposed file's content from stdin without
  writing it, with its configuration read at a given oid. Default: none exists, so a session
  check on urzua is `check-missing` and every path is `refuse`.
- **(b) The decider finding.** Its exact shape: the group's id, whether it carries the members'
  logins, and whether membership is static or computed. Default: a decider finding that garita
  cannot resolve to members is `refuse`.
- **(c) urzua's p95 on one file.** Whether it fits inside 1.5 s, with startup. Default: the 1.5 s
  timeout stands, and a slower urzua is `refuse`.
- **(d) Rules by path or by content.** Which urzua rules depend on a file's content and which on
  its path alone, so garita can skip urzua when the path settles the answer. Default: urzua runs on
  every path its globs match.
- **(e) Context from the work tree.** §2 lets a check read other files from the work tree. The
  alternative is the base tree plus the proposed paths, which misses the session's own other
  edits. Default: the work tree, for content findings only.

## Non-goals

- Running tests, builds or any check that executes the change's code in session.
- Keeping session state: answers, receipts and retries are the harness's.
- Judging Bash writes before they land (RFC-12).
- Counting approvals, or reading a chat answer in CI (RFC-11 draft).

## References

- RFC-1 §2 (scopes), §3 (checks), §5 (output, extended contract) and §7 (surfaces).
- RFC-2 §1 (the adapter interface), §3 (parse and crashes) and §6 (native tools).
- RFC-3 §3 (policy) and §6 (`risk`).
- The draft RFC-12 in PR #93 (https://github.com/urzuahq/garita/pull/93): the pins, the mode table,
  binding and the session answer.
- The draft RFC-11 in PR #89 (https://github.com/urzuahq/garita/pull/89): approvals belong to the
  forge.
- `rust/crates/garita-core/src/adapter/mod.rs`: `ToolOutput` and `ParseContext`, which gain the
  input.
- agent-cli-kit RFC-1 and RFC-3: the contract a native tool meets.
