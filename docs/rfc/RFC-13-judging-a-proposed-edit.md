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
   `refuse`, and CI requires X through the forge's approvals (RFC-11).
4. **Anything that fails is `refuse`.**

The shape is the maintainer's of 2026-12-01: the agent talks to the agent harness (`agent-harness`),
which keeps the session's state (hooks, guardrails, questions to the person, receipts); the harness
talks only to garita; garita is stateless, holds the policy and the adapters, gives one verdict, and
reaches urzua, tests and linters through its adapters. Until `garita judge` ships, the harness's
seam sits inside urzua (decision 785 (a)).

## Amends

- **RFC-1 §3, a check's keys.** A check gains `session`: `true`, `false`, or `{ timeout: <dur> }`
  (§2). It is `true` for a `native: urzua` check and `false` for every other when omitted. Setting
  it is allowed only on checks of kind `lint`, `format` and `records`, and is a configuration error
  on a check with `via`, or on one whose adapter or native tool declares no `input` (below).
- **RFC-2 §1 and §6, the adapter interface.** An adapter gains an `input` part, declared in
  `identity`: whether it can judge content given as bytes, how it passes them to the tool, and how
  it pins the tool's own configuration to a given commit with work-tree discovery off (§2). A
  native tool, which has no adapter, declares the same in its `describe`.
- **RFC-1 §7, "Agent hook".** As RFC-12 amends it, with `garita judge` in place of `garita policy`
  for write tools that give the bytes before the write (§1).

This record builds on two merged drafts: RFC-12 for the pins, the mode table, binding and the
session answer, and RFC-11 for approvals on the forge. It changes neither.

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
  edit, the harness applies the edit first. garita reads each `--content` once into memory, hashes
  those bytes, and hands the same bytes to every check (§2); it never passes the harness's path to
  a tool. A MultiEdit is one call with a pair per file. A path
  given twice is `not-run` (agent-cli-kit RFC-7 §3), and so is a `--path` without its
  `--content`, garita's own usage error; a harness reads `not-run` as `refuse`. Content over 1 MiB for a path or
  10 MiB in all is `refuse` for every path (`bad-input`).
- **The query document.** The same request may come as agent-cli-kit RFC-7 §3's `judge` query
  document on stdin. Each pin comes once, as a document key or as a flag; given both ways, the
  call is `not-run`.
- **`--person`** (Phase 2; Phase 1 takes no person) is the forge login of the person attached to the session, from the harness's own
  configuration, read at session start and never from the repository. Without it, `ask` is
  `refuse` (RFC-12 open question 9). garita does not authenticate it: the harness's configuration
  lives outside the repository and is read-only to the session, and a login set there wrongly is
  an accepted risk.
- **It writes nothing**, keeps no state between calls and writes no receipt. The harness keeps its
  own. `describe` declares it safe.

**The verdict is the strictest of every source,** ordered `refuse` > `ask` > `allow`:

- each path's RFC-12 answer (`kind`), from the policy at the merge base and the tip (RFC-12 §1);
- each session check (§2): a decider finding decides as §4 says, whatever its severity; any other
  finding at `error` is `refuse`; otherwise `allow`. Findings at `warning` and `info` are reported
  and decide nothing.

`ask.whom` is the union of the groups every `ask` needs, and `ask.why` lists each source. A
`refuse` lists every reason, not the first. Checks still run when a path's `kind` is `refuse`, so the
agent sees every problem at once; a path refused by RFC-12 rows 1 to 3 is passed to no check.

**The top-level `verdict` governs every path in the call.** A harness acts on it alone, not on a
path's own `verdict`, so a MultiEdit is written whole or not at all. A finding with no file, or with
a file outside the call, counts against every path.

```json
{
  "schema_version": 1,
  "status": "fail",
  "judge": {
    "tip": "<commit>", "merge_base": "<commit>",
    "verdict": "ask",
    "whom": [ { "group": "deciders", "source": "urzua" } ],
    "why": [ { "path": "docs/adr/ADR-4-x.md", "check": "records",
               "rule": "diff.decider-required" } ],
    "reasons": [],
    "bound": [ { "path": "docs/adr/ADR-4-x.md", "sha256": "<hex>" } ],
    "paths": [ { "path": "docs/adr/ADR-4-x.md", "sha256": "<hex>", "kind": "allow",
                 "reason": "no-person-needed", "verdict": "ask" } ],
    "checks": [ { "name": "records", "status": "pass", "duration_ms": 1900,
                  "findings": [ { "rule": "diff.decider-required", "severity": "error",
                                  "file": "docs/adr/ADR-4-x.md", "message": "…",
                                  "record": "ADR-4", "field": "Status",
                                  "from": "Draft", "to": "Accepted", "gate": "…",
                                  "group": "deciders", "logins": ["…"] } ] } ]
  }
}
```

- `status` is `pass` with exit 0 when the call ran to `allow`, `fail` with exit 1 when it ran to
  `ask` or `refuse` (as `garita policy` does; agent-cli-kit RFC-7 §5 leaves the word to the tool),
  and `not-run` with exit 2 when it could not: bad pins, no repository, or the 10 s ceiling (§3).
  The example is a sketch of garita's `judge` key; RFC-7's top-level `verdict`, with its `base`
  and `person` echo and each cause's `<source>/` rule and `message`, sits beside it (§6).
- The call's word is `allow`, `ask` or `refuse`. `whom` and `why` are empty unless it is `ask`;
  `reasons` is empty unless it is `refuse`. A path's own `kind` and `reason` are RFC-12's; its
  `verdict` is the strictest of its `kind` and its findings.
- A path whose `kind` is `ask` (RFC-12 row 6) adds `{ "group": null, "source": "policy" }`: any person attached
  to the session.
- **`bound`** is what an answer covers. The harness binds an `allow` or a person's answer to each
  path and its sha256, and checks the bytes written after the write, as RFC-12 §4 says. Different
  bytes need a new call.
- **Write tools that give no bytes first** (NotebookEdit, the `mcp__` tools) are judged as RFC-12 §4
  judges them: `garita policy` before, and `garita judge` after, where anything but `allow` stops
  the session. The harness copies the file from disk to a file outside the work tree, after RFC-12
  §4's link and hard-link checks on the path, and passes the copy as `--content`.
- **Anything else is `refuse`**, for every path: a `not-run`, a word the client does not know, a
  path missing from `paths`, or no answer within its ceiling. A harness acts on the call's word, and
  reads `not-run` as `refuse`.

### 2. Which checks run in session

**Only checks with `session` set,** each with its own timeout:

```yaml
checks:
  records:
    native: urzua
    globs: ["docs/**"]           # its record directories
    session: true                # the default for urzua, 3 s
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
- **How urzua runs.** `urzua check --stdin-path <path>`, from urzua 0.4.17, with the proposed bytes
  on stdin: one run per path, in parallel. It prints its JSON report and writes nothing. urzua
  reports nothing for a path outside its record directories, so garita skips it for any path
  outside the check's `globs`, read at the merge base and the tip and matched folded (below), and
  an edit to a non-record file does not pay urzua's cost. The check's `globs` name exactly those
  directories; with none, urzua runs on every path, and its silence outside its record
  directories is a pass, not a `no-op`.
- **Fast linters are opt-in,** and only when their adapter takes content as input. Tests and builds
  never run in session: they need the whole tree, take longer than the budget, and run code the
  change wrote.
- **The policy that marks them is the one RFC-12 reads:** `.garita/config.yaml` at the merge base
  and the tip. The work tree's configuration is never read, so the session cannot turn a check off.
  The session can choose an old merge base, so each side counts only toward the stricter:
  - a check defined and marked on one side only runs with that side's definition;
  - a check defined on both, with the same `run`, `parser`, `native` or `builtin`, runs once when
    either side marks it, with the union of `globs`, the intersection of `exclude`, the lower
    `min_severity` and the shorter timeout;
  - a check whose command, parser or tool differs between the sides runs once per side, each with
    its own definition, and both results count.
- **A check's globs apply,** matched exactly and folded (RFC-12 §3); a path is the check's when
  either match says so. A check runs with every path that is its own, and the checks run in
  parallel. A check no path matches is skipped with `no-input`.
- **Nothing is quiet in session.** A `no-op`, or an `examined` count below the number of paths given
  to the check, is `refuse`. `min_severity` never suppresses a decider finding (§4) or garita's own
  findings about a check.

**The adapter's input.** For each path: the repo-relative path, the bytes, and a commit. An adapter
passes the bytes on a stdin or pipe garita owns, never as a path, and nothing is written to disk.
Its `input` part says how the tool's own configuration is pinned to that commit with work-tree
discovery off; an adapter that cannot pin it cannot be marked `session`.

- **The tool's configuration** (urzua's record types, decider groups and their members) is read at
  the merge base and at the tip, never from the work tree, so the session cannot add itself to a
  group. The check runs under each, and the findings of both runs are kept.
- **urzua, until it reads at a commit** (open question a, still open). `--stdin-path` discovers
  urzua's configuration from the work tree, so urzua is marked `session` as the one exception to the rule
  above, with two limits: every decider finding is `refuse`, since its logins come from a
  configuration the session can edit; and garita refuses the whole call unless RFC-12 gives
  `.urzua/**` the mode `refuse`, so the session cannot write the configuration urzua discovers
  through a write tool.
- **Anything that can produce a decider finding** comes from those two commits plus the proposed
  bytes: the configuration, the previous version of each path, and the records it links to. The
  session can change a linked record or the previous version in the work tree first, so the work
  tree never decides who must answer.
- **Context from the work tree.** A check that needs other files to judge one runs once against
  each commit's tree with the proposed paths in place, and once against the work tree with the
  proposed paths in place, under the tip's configuration. The findings of every run are kept, so
  the stricter result holds. A decider finding from the work-tree run can only add a group to
  `whom`, never remove one (Decided so far, e).

### 3. Latency

- **Budget:** 2 s at p95 for up to 10 paths, on a local repository, measured in a benchmark beside
  RFC-12's 100 ms for the query, once urzua's corpus cache ships. Until then urzua's measured p95
  on one file is 1.93 s, the adapter budget for a call that runs urzua is 2.5 s at p95 (accepted by
  urzua's maintainers' agent, 2026-12-02), and the 3 s timeout is the kill.
- **Each check** stops at its `session.timeout`, 1.5 s when omitted. A `native: urzua` check
  defaults to 3 s until urzua's tree-keyed corpus cache ships, then to 1.5 s. urzua's cache
  milestone targets 1.5 s.
- **The whole call** stops at 10 s and answers `not-run`, which the harness treats as `refuse`, well
  inside the harness's 120 s hook ceiling.

A check that times out is killed with its process group, and garita stops reading its pipes at the
deadline. Its findings so far are discarded. RFC-1 §4's budgets, demotion and `timeout.factor` do
not apply in session: a session check is never demoted, and its own timeout is its only limit.

### 4. urzua's "needs decider group X"

urzua reports that a change needs a decider group X with this finding, in the shape urzua's
maintainers' agent gave on 2026-12-02 (not yet built):

```json
{ "rule": "diff.decider-required", "record": "ADR-4", "field": "Status",
  "from": "Draft", "to": "Accepted", "gate": "…", "group": "deciders", "logins": ["…"] }
```

`group` is the "needs group X". `logins` are the group's members in urzua's authority table at the
commit urzua ran at. urzua emits this and stops judging approvers (decision 784); the approvals
themselves are read by garita from GitHub.

- **When `--person` is a member of X,** it becomes `ask{whom: X}`. The harness puts the question to
  that person through the host's prompt or question tool, and binds the answer to the path and the
  sha256, as RFC-12 §2 says.
- **Otherwise it is `refuse`,** with the reason `needs X`. The agent stops. In CI, X is required
  through the forge's approvals: GitHub is the approvals ledger, and garita is the one reader of
  what GitHub computes (RFC-11, option b).
- **Membership** is the finding's `logins` from the run at the merge base and the run at the tip
  (§2), checked against `--person`. The person counts as a member of X only when X lists them at
  both commits. A finding with no `logins`, or one from a run that read the work tree's
  configuration (§2), is `refuse`.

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
| Its output cannot be parsed, whatever the exit code | `check-unreadable` |
| A native tool exited 2: it could not run, `not-run` under RFC-2 §6 | `check-not-run` |
| A finding of a kind garita does not know, or a `contract_version` major it does not speak | `check-unknown` |

RFC-2 §3's `<tool>/unrecognized-output` finding refuses the same way. So does output it cannot read
from a tool that exited zero: RFC-2 §3 reads oxlint's zero-exit unreadable output as clean, and in
session that exception does not hold. RFC-1's `on_crash: warn` does not apply in session. A check's
failure refuses the call, and the call's `status` is `fail` (§1).

### 6. Contracts

The adapter input (a path, its proposed bytes and a commit), the verdict (`allow`, `ask`, `refuse`,
`whom`, `why`, `reasons`, `bound`) and the decider finding (§4) are proposed to agent-cli-kit, so a
native tool can take proposed content and a harness can read any judge's answer. The kit owns them; garita
implements them. agent-cli-kit RFC-7 fixes the request and verdict shapes, and where §1's example
differs, RFC-7 wins: the verdict sits under a top-level `verdict` key, and the call's word is
`verdict.kind`; in garita's `judge.paths`, a path's RFC-12 answer is its `kind` in place of
`mode`, and its strictest word is garita's own `verdict`; and each reason carries a `<source>/`
`rule`, `path` and `message`. garita's own keys beside them are its extended
contract (RFC-1 §5).

## Phases

- **Phase 1:** `garita judge` with RFC-12's query and urzua 0.4.17's `--stdin-path`, `allow` and
  `refuse` only: a decider finding is `refuse`, the finding shape is §4's, and urzua's timeout is
  3 s. Needs RFC-12 Phase 1. Until urzua emits `diff.decider-required`, a change to a field a
  decider gate covers produces no finding, so every path inside the urzua check's `globs` is
  `refuse` in session; that rule lifts when urzua ships the finding.
- **Phase 2:** `--person` and `ask` for decider findings, after RFC-12 Phase 3 builds the session
  answer, and urzua reads at a commit (open question a).
  urzua's timeout drops to 1.5 s when its corpus cache ships.
- **Phase 3:** the `input` part for the built-in adapters whose tools take content without a file,
  each against a recorded run (RFC-2 §3), and opt-in `session` for them.

## Decided so far

Answers from urzua's maintainers' agent, 2026-12-02, to this record's open questions (b) to (d) and
part of (a); the default that settles (e); and the harness seam of decision 785 (a). Each default an answer replaces is removed or
restated below.

- **Entry point (a, part).** `urzua check --stdin-path <path>`, from 0.4.17, reads the proposed
  content on stdin and judges it as that path, prints JSON and writes nothing (§2).
- **The decider finding (b).** `{rule: "diff.decider-required", record, field, from, to, gate,
  group, logins}`: `group` is the "needs group X", `logins` its members (§4). Not yet built;
  proposed to agent-cli-kit (§6).
- **Latency (c).** Measured p95 on one file is 1.93 s. The accepted adapter budget is 2.5 s at p95,
  and the 3 s timeout stays as the kill. urzua's cache milestone targets 1.5 s (§3).
- **Rules by path (d).** urzua is skipped for paths outside its record directories, so non-record
  edits do not pay its cost (§2).
- **Context from the work tree (e).** Settled by its stated default, which needs no urzua answer:
  a check runs against each commit's tree and against the work tree, each with the proposed paths
  in place, and the stricter result holds (§2).
- **The harness seam.** It goes inside urzua now and moves to its own component after `garita
  judge` (decision 785 (a)).

## Open questions

Each has a default that fails closed, which holds until it is answered. (b), (c), (d) and (e) are
settled (Decided so far). Only (a) is open.

- **(a) urzua at a commit.** The entry point is answered (`--stdin-path`, Decided so far). Still
  open: how `urzua check --stdin-path` reads its configuration, authority, the previous version and
  linked records at a given commit, with no discovery from the work tree, so garita can run it at
  the merge base and at the tip. Default: it reads the work tree, and every decider finding is
  `refuse` (§2).

## Non-goals

- Running tests, builds or any check that executes the change's code in session.
- Keeping session state: answers, receipts and retries are the harness's.
- Judging Bash writes before they land (RFC-12).
- Counting approvals, or reading a chat answer in CI (RFC-11).
- Judging a pull request's decider verdict through `garita run`: a change can add a check that
  alters what a native check reads, so that verdict belongs in a CI job that runs no code from the
  change.

## References

- RFC-1 §2 (scopes), §3 (checks), §5 (output, extended contract) and §7 (surfaces).
- RFC-2 §1 (the adapter interface), §3 (parse and crashes) and §6 (native tools).
- RFC-3 §3 (policy) and §6 (`risk`).
- RFC-12, merged as a Draft in #93 (MILE-7 finishes it): the pins, the mode table, binding and the
  session answer.
- RFC-11, merged as a Draft in #89 (MILE-6 amends it): approvals belong to the forge.
- `rust/crates/garita-core/src/adapter/invoke.rs`: the invoke half, which gains the input.
- agent-cli-kit RFC-1 and RFC-3: the contract a native tool meets.
- agent-cli-kit RFC-7: the query document, the verdict, the judge report and the needs finding.
