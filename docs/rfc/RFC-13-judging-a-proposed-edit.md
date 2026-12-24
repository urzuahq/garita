---
Stable-Id: 01M8ST7KNP2FZJH3N5FM8JW0H2
Status: Draft
Date: 2026-12-01
Author: beauwilliams
---
# 13 — Judging a proposed edit

> Amended 2026-12-09, in answer to "garita RFC-12/13: treat the session gate as steering, not a
> boundary?": "a" (decision 1977): `garita judge` is steering. It reads the policy and each check's
> definition from the fetched target ref, as RFC-12 now does; the pins, the check after a write and
> the rules that exist only to resist a session working against the gate are dropped; a check that
> cannot run allows with a warning; and a write judged after it lands is reported with a
> `next_action`, never ending the session. RFC-1's threat model (decision 1974) puts the one
> boundary at the forge's required review on protected paths. See Decided so far. This record
> stays a Draft.

> Amended 2026-12-15 for urzua's ADR-109, which decision 3885 accepted: the agent harness moves out
> of urzua and calls `garita judge` for one verdict. With urzua 0.4.28 or later, garita reaches urzua
> through `urzua judge` and takes urzua's verdict into its own (§2). urzua's decider finding is
> `status.decider-group-needed`, as urzua shipped it (§4). Under `urzua judge`, urzua reads its
> configuration and authority table at the target ref's commit, not in the work tree (decision
> 3958).

## Summary

RFC-12 lets the agent harness ask, before a write, whether a path needs a person. It cannot ask
whether the content is acceptable: a record that breaks urzua's rules, or one only a decider group
may make, is written in session and refused only in CI. This RFC proposes:

1. **One command,** `garita judge`, that takes RFC-12's inputs and the proposed content of each path,
   runs the policy query and the checks marked for the session, and answers with one verdict:
   `allow`, `ask{whom, why}` or `refuse{reasons}`, bound to each path and the sha256 of its content.
2. **Only fast, read-only checks run in session,** each with its own timeout: urzua by default, fast
   linters when a repository opts in, never tests or builds. They read the proposed content from
   the adapter's input, never from disk.
3. **urzua's "needs decider group X" becomes `ask` only for a person in X.** Otherwise it is
   `refuse`, and the forge requires X through its approvals (RFC-11).
4. **A check that cannot run is `allow` with a warning,** as RFC-1 §1 fails open on
   infrastructure.

Like RFC-12's query, the verdict is steering: advice an honest agent follows. The one boundary is
the forge's required review on protected paths (RFC-1 §1, "Threat model"; RFC-11 §3).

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
  it finds the tool's own configuration (§2). A native tool, which has no adapter, declares the
  same in its `describe`.
- **RFC-1 §7, "Agent hook".** As RFC-12 amends it, with `garita judge` in place of `garita policy`
  for write tools that give the bytes before the write (§1).
- **RFC-1 §1, in session.** "Fail closed on garita, fail open on infrastructure" blocks on a tool
  that cannot start and on a native tool that reports it could not run. In session both are a
  `warning` instead (§5). A tool that exited non-zero still blocks: that is a verdict.

This record builds on two merged drafts: RFC-12 for the policy source, the mode table, binding and
the session answer, and RFC-11 for approvals on the forge. It changes neither.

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
garita judge --work-tree <dir> --base <ref> [--offline] [--person <login>] \
  --path <p> --content <file|-> [--path <p> --content <file|->]...
```

- **`--work-tree`, `--base` and `--offline`** are RFC-12 §1's, with the same meaning.
- **`--path` and `--content` come in pairs.** `--content` names a file outside the work tree, or `-`
  for stdin, which at most one path may use. It holds the full file the write would leave; for an
  edit, the harness applies the edit first. garita reads each `--content` once into memory, hashes
  those bytes, and hands the same bytes to every check (§2); it never passes the harness's path to
  a tool. A MultiEdit is one call with a pair per file. A path given twice is `not-run`
  (agent-cli-kit RFC-7 §3), and so is a `--path` without its `--content`, garita's own usage
  error, which a harness reads as `refuse` (below). Content over 1 MiB for a path or 10 MiB in all
  is `refuse` for every path (`bad-input`).
- **The query document.** The same request may come as agent-cli-kit RFC-7 §3's `judge` query
  document on stdin. Each input comes once, as a document key or as a flag; given both ways,
  the call is `not-run`.
- **`--person`** (Phase 2; Phase 1 takes no person) is the forge login of the person attached to
  the session, from the harness's own configuration, never from the repository. Without it, `ask`
  is `refuse` (RFC-12 open question 9). garita does not authenticate it; a login set wrongly
  steers the session wrongly, and the forge's review still decides.
- **It writes nothing**, keeps no state between calls and writes no receipt. The harness keeps its
  own. `describe` declares it safe.

**The verdict is the strictest of every source,** ordered `refuse` > `ask` > `allow`:

- each path's RFC-12 answer (`kind`), from the policy at the fetched target ref (RFC-12 §1);
- each session check (§2): a decider finding decides as §4 says, whatever its severity; any other
  finding at `error` is `refuse`; otherwise `allow`. Findings at `warning` and `info` are reported
  and decide nothing. A check that cannot run adds a `warning` and decides nothing (§5).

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
    "tip": "<commit>",
    "verdict": "ask",
    "whom": [ { "group": "deciders", "source": "urzua" } ],
    "why": [ { "path": "docs/adr/ADR-4-x.md", "check": "records",
               "rule": "status.decider-group-needed" } ],
    "reasons": [],
    "bound": [ { "path": "docs/adr/ADR-4-x.md", "sha256": "<hex>" } ],
    "paths": [ { "path": "docs/adr/ADR-4-x.md", "sha256": "<hex>", "kind": "allow",
                 "reason": "no-person-needed", "verdict": "ask" } ],
    "checks": [ { "name": "records", "status": "pass", "duration_ms": 1900,
                  "findings": [ { "rule": "status.decider-group-needed", "severity": "info",
                                  "file": "docs/adr/ADR-4-x.md", "message": "…",
                                  "detail": { "record": "ADR-4", "field": "Status",
                                              "from": "Draft", "to": "Accepted", "gate": "…",
                                              "group": "deciders", "logins": ["…"],
                                              "authority_rev": "<commit>" } } ] } ]
  }
}
```

- `status` is `pass` with exit 0 when the call ran to `allow`, `fail` with exit 1 when it ran to
  `ask` or `refuse` (as `garita policy` does; agent-cli-kit RFC-7 §5 leaves the word to the tool),
  and `not-run` with exit 2 when it could not: bad input (`usage`), no repository or the 10 s
  ceiling (§3) (both `environment`). The harness reads a `not-run` by its `error.kind`, as RFC-12
  §1 says.
  The example is a sketch of garita's `judge` key; RFC-7's top-level `verdict`, with its `base`
  and `person` echo and each cause's `<source>/` rule and `message`, sits beside it (§6).
- The call's word is `allow`, `ask` or `refuse`. `whom` and `why` are empty unless it is `ask`;
  `reasons` is empty unless it is `refuse`. A path's own `kind` and `reason` are RFC-12's; its
  `verdict` is the strictest of its `kind` and its findings.
- A path whose `kind` is `ask` (RFC-12 row 6) adds `{ "group": null, "source": "policy" }`: any person attached
  to the session.
- **`bound`** is what an answer covers. The harness binds an `allow` or a person's answer to each
  path and its sha256. Different bytes need a new call.
- **Write tools that give no bytes first** (NotebookEdit, the `mcp__` tools) are judged by path
  with `garita policy` before the write (RFC-12 §4), and with `garita judge` after it. The harness
  copies the file from disk to a file outside the work tree and passes the copy as `--content`.
  Anything but `allow` is reported to the agent with a `next_action`, as RFC-12 §1 reports a Bash
  write, and the session goes on.
- **When garita cannot answer**, the harness does as RFC-12 §1 says: a `not-run` whose
  `error.kind` is `environment`, or no answer within its ceiling, is allow with a warning; a
  `not-run` whose kind is `usage`, `config` or `internal`, no garita on the machine, a word the
  client does not know, or a path missing from `paths` is `refuse` for every path.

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
- **How urzua runs.** With urzua 0.4.28 or later whose `describe` lists `judge`, garita runs
  `urzua judge` once, with every path that is the check's, and sends an agent-cli-kit RFC-7 judge
  query on stdin. In that query, `base` is the full commit id of the fetched target ref, the commit
  RFC-12 reads the policy at. `person` is null in Phase 1 (`--person` from Phase 2), and each path
  carries its proposed bytes in standard base64. urzua judges each path as its editor hook does,
  adds the findings `check --stdin-path` gives, prints an RFC-7 judge report and writes nothing.
  With that `base`, urzua reads its configuration, its authority table and each record's committed
  state at the target ref, so a gate an agent removes in the work tree still applies. It still
  finds the file a write reaches in the work tree (decision 3958). With an older urzua, or one whose `describe` lists no `judge`, garita
  runs `urzua check --stdin-path <path>` (urzua 0.4.17 or later) with the proposed bytes on stdin,
  one run per path, in parallel. Either way, urzua reports nothing for a path outside its record
  directories, so garita skips it for any path
  outside the check's `globs`, read at the target ref and matched folded (below), and an edit to
  a non-record file does not pay urzua's cost. The check's `globs` name exactly those
  directories; with none, urzua runs on every path, and its silence outside its record
  directories is a pass, not a `no-op`.
- **urzua's verdict.** Under `urzua judge`, the report's `verdict.kind` is urzua's word for the
  check's paths, and garita reads it with the exit code:
  - **`allow` with exit 0** allows, unless a finding refuses the path. The report's `findings` are
    read as any gate report's are, so a decider finding (§4) refuses even under urzua's `allow`.
  - **`refuse` with exit 1** refuses. Each of urzua's `reasons` passes through as a cause under
    `urzua/<rule>`, with its path and message.
  - **`ask` with exit 1** is `refuse` in Phase 1, since garita builds no `ask` before Phase 2. Each
    entry of urzua's `why` becomes a cause under `urzua/<rule>` on its path, so the refusal names
    what urzua would have asked about.
  - garita's own `whom` and `why` stand. urzua's are not copied, so a verdict names only the groups
    garita resolved from the decider findings (§4), and in Phase 1 both are empty (§1).
  - **A `kind` that disagrees with the exit code** decides by the stricter of the two. A readable
    `refuse` or `ask` after exit 0 is still that verdict, since a report garita can read is not
    `check-unreadable`. `allow` after exit 1, or a report garita cannot read after exit 1, is
    `check-unreadable` at `error`, and `refuse` (§5). After exit 0, a report garita cannot read is
    `check-unreadable` at `warning`.
  - **Exit 2, `not-run`,** is `check-not-run`, a check that cannot run (§5).
- **Fast linters are opt-in,** and only when their adapter takes content as input. Tests and builds
  never run in session: they need the whole tree, take longer than the budget, and run code the
  change wrote.
- **The policy that marks them is the one RFC-12 reads:** `.garita/config.yaml` at the fetched
  target ref. The work tree's configuration is not read, so a check is marked by the policy on the
  target, not by one being edited.
- **A check's globs apply,** matched exactly and folded (RFC-12 §3); a path is the check's when
  either match says so. A check runs with every path that is its own, and the checks run in
  parallel. A check no path matches is skipped with `no-input`.
- **Nothing is quiet in session.** A `no-op`, or an `examined` count below the number of paths given
  to the check, is a `warning`, never a silent pass (RFC-1 §1). `min_severity` never suppresses a
  decider finding (§4) or garita's own findings about a check.

**The adapter's input.** For each path: the repo-relative path and the bytes. An adapter passes
the bytes on a stdin or pipe garita owns, never as a path, and nothing is written to disk. The
tool finds its own configuration as it does outside a session, from the work tree; its `input` part
says how.

- **Context from the work tree.** A check that needs other files to judge one (urzua's
  configuration and decider groups, the previous version of a path, the records it links to) runs
  once against the work tree with the proposed paths in place (Decided so far, e). `urzua judge` is
  the exception: it reads that context at the target ref's commit (decision 3958).
- **Reading at a commit** (the tool's configuration and the context at the target ref, with
  work-tree discovery off) resists a session that edits them to change its own verdict. That is
  the optional hardened profile's concern (RFC-1 §1), not this record's.

### 3. Latency

- **Budget:** 2 s at p95 for up to 10 paths, on a local repository, measured in a benchmark beside
  RFC-12's 100 ms for the query, once urzua's corpus cache ships. Until then urzua's measured p95
  on one file is 1.93 s, the adapter budget for a call that runs urzua is 2.5 s at p95 (accepted by
  urzua's maintainers' agent, 2026-12-02), and the 3 s timeout is the kill.
- **Each check** stops at its `session.timeout`, 1.5 s when omitted. A `native: urzua` check
  defaults to 3 s until urzua's tree-keyed corpus cache ships, then to 1.5 s. urzua's cache
  milestone targets 1.5 s.
- **The whole call** stops at 10 s and answers `not-run`, which the harness treats as allow with a
  warning (§1), well inside the harness's 120 s hook ceiling.

A check that times out is killed with its process group, and garita stops reading its pipes at the
deadline. Its findings so far are discarded, and the timeout is a `warning` (§5). RFC-1 §4's
budgets, demotion and `timeout.factor` do not apply in session: a session check is never demoted,
and its own timeout is its only limit.

### 4. urzua's "needs decider group X"

urzua reports that a change needs a decider group X with `status.decider-group-needed` (urzua's
MILE-391, from urzua 0.4.28). The finding is at `info`, one per status gate that names the move:

```json
{ "rule": "status.decider-group-needed", "severity": "info", "file": "docs/adr/ADR-4-x.md",
  "message": "…",
  "detail": { "record": "ADR-4", "field": "Status", "from": "Draft", "to": "Accepted",
              "gate": "…", "group": "deciders", "logins": ["…"], "authority_rev": "<commit>" } }
```

`urzua judge` adds RFC-7's `needs: {group, logins, resolved_at}` to the same finding. Under `check
--stdin-path`, garita reads them from `detail`, never from `message`. `group` is the "needs group
X". `logins` are the group's members in the committed authority table urzua read, at
`authority_rev`. `diff.decider-required`, which urzua still reports beside it, is a decider finding
too. A decider finding decides as below whatever its severity. urzua emits it and stops judging
approvers (decision 784); the approvals themselves are read by garita from GitHub.

- **When `--person` is a member of X,** it becomes `ask{whom: X}`. The harness puts the question to
  that person through the host's prompt or question tool, and binds the answer to the path and the
  sha256, as RFC-12 §2 says.
- **Otherwise it is `refuse`,** with the reason `needs X`, and the agent does not write it. On the
  forge, X is required through its approvals: GitHub is the approvals ledger, and garita is the
  one reader of what GitHub computes (RFC-11, option b).
- **Membership** is the finding's `logins`, checked against `--person`. A finding with no `logins`
  is `refuse`: there is no one to ask.

The chat answer gates the session only (decision 643, as RFC-12 §2 holds it): it never counts as a
forge approval or fills a review seat, and garita neither reads nor records it.

### 5. A check that cannot run is `allow` with a warning

Each of these gives a `warning` finding naming the check, on every path it was given, and decides
nothing. The call's verdict comes from the other sources (§1). This is RFC-1 §1's fail open on
infrastructure, applied to every way a session check can fail to run. It goes further than RFC-1
§1, which blocks on a tool that cannot start and on a native tool that exits 2 because it could not
run: in session the gate is steering, and CI, where the repository runs the check, detects what it
would have found. A tool that ran and exited non-zero gave a verdict, so it is not a check that
cannot run: a non-zero exit never becomes a pass (RFC-1 §1), and it is `refuse` even when garita
cannot read its output.

| Failure | Rule |
|---|---|
| The tool's binary is missing or cannot start | `check-missing` |
| It was killed or timed out (RFC-2 §3) | `check-crashed` |
| It exceeded its timeout | `check-timeout` |
| It exited zero and its output cannot be parsed | `check-unreadable` |
| A native tool exited 2: it could not run, `not-run` under RFC-2 §6 | `check-not-run` |
| It exited zero, and a finding is of a kind garita does not know, or a `contract_version` major it does not speak | `check-unknown` |
| It examined nothing, or fewer paths than it was given (§2) | `check-quiet` |

RFC-2 §3's `<tool>/unrecognized-output` finding is a `warning` the same way when the tool exited
zero. A report's `status` is the tool's own word (agent-cli-kit RFC-7 §5), such as urzua's
`findings-present`: garita takes only `not-run` from it, and decides by the exit code, `blocking`
and the findings (added 2026-12-23, MILE-17). In session these are warnings whatever the check's `on_crash` says. Output garita cannot read
from a tool that exited non-zero, or that blocks and reports no error, is `check-unreadable` at
`error`, and `refuse`.

### 6. Contracts

The adapter input (a path and its proposed bytes), the verdict (`allow`, `ask`, `refuse`,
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
  3 s. Needs RFC-12 Phase 1. Below urzua 0.4.28, a change to a field a decider gate covers produces
  no finding, so every path inside the urzua check's `globs` is `refuse` in session
  (`garita/record-in-session`). From urzua 0.4.28, which ships `status.decider-group-needed`,
  urzua's report judges those paths, and garita reaches urzua through `urzua judge` (§2). MILE-14
  builds §4's finding and the version gate, and MILE-15 builds the switch to `urzua judge`. Until
  they ship, garita 0.6.1 matches only `diff.decider-required` and runs `check --stdin-path`.
- **Phase 2:** `--person` and `ask` for decider findings, after RFC-12 Phase 3 builds the session
  answer. urzua's timeout drops to 1.5 s when its corpus cache ships.
- **Phase 3:** the `input` part for the built-in adapters whose tools take content without a file,
  each against a recorded run (RFC-2 §3), and opt-in `session` for them.

## Decided so far

Answers from urzua's maintainers' agent, 2026-12-02, to this record's open questions (b) to (d) and
part of (a); the default that settles (e); the harness seam of decision 785 (a); and the
maintainer's decision 1977, which settles the rest of (a) and restates (e). Each default an answer
replaces is removed or restated below.

- **Entry point (a, part).** `urzua check --stdin-path <path>`, from 0.4.17, reads the proposed
  content on stdin and judges it as that path, prints JSON and writes nothing. From 0.4.28, `urzua
  judge` takes an RFC-7 judge query and answers with urzua's verdict (§2).
- **The decider finding (b).** `status.decider-group-needed`, with `detail: {record, field, from,
  to, gate, group, logins, authority_rev}`, built by urzua's MILE-391 for 0.4.28. `group` is the
  "needs group X" and `logins` are its members (§4). Under `urzua judge`, it carries RFC-7's
  `needs`.
- **Latency (c).** Measured p95 on one file is 1.93 s. The accepted adapter budget is 2.5 s at p95,
  and the 3 s timeout stays as the kill. urzua's cache milestone targets 1.5 s (§3).
- **Rules by path (d).** urzua is skipped for paths outside its record directories, so non-record
  edits do not pay its cost (§2).
- **Context from the work tree (e).** Restated by decision 1977: a check runs once against the
  work tree with the proposed paths in place (§2). The runs against each commit's tree resisted a
  session editing the context, which is the hardened profile's concern.
- **The harness seam.** It goes inside urzua now and moves to its own component after `garita
  judge` (decision 785 (a)).

Decided by the maintainer on 2026-12-09, in answer to "garita RFC-12/13: treat the session gate as
steering, not a boundary?": "a) Steering: read the policy from the fetched target ref; drop the
pins and race-window checks; offline uses the last fetch with an info finding; a check that can't
run gives allow plus a warning (RFC-1's fail-open on infrastructure); a Bash write to a protected
path is reported with a next_action, not session-ending" (decision 1977):

- **The verdict is steering** (Summary). The one boundary is the forge's required review on
  protected paths (RFC-1 §1, decision 1974).
- **The fetched target ref, as RFC-12 reads it** (§1, §2). The session checks come from the
  policy there; the rules for combining a check defined differently at the merge base and the tip
  are dropped.
- **No pins and no check after a write** (§1). The harness binds a verdict to the bytes, and does
  not check the bytes written.
- **urzua at a commit (a, the rest).** No longer needed in session: urzua finds its configuration
  in the work tree (§2), and a decider finding becomes `ask` or `refuse` by its `logins` (§4).
  Reading at a commit is the hardened profile's concern. The rule that a decider finding from a
  configuration read in the work tree is `refuse`, and the rule that refused the call unless
  RFC-12 refused `.urzua/**`, are dropped.
- **A check that cannot run is `allow` with a warning** (§5), as RFC-1 §1 fails open on
  infrastructure; so is a call that runs past its 10 s ceiling (§1, §3).
- **A write judged after it lands is reported with a `next_action`** (§1), and the session goes
  on.

Decided by the maintainer on 2026-12-15 on the status page, in answer to "garita judge: send urzua
the work tree (null) or the target ref's commit as base?": "sha: send the target ref's commit"
(decision 3958):

- **urzua at the target ref under `urzua judge`** (§2). garita sends the full commit id of the
  fetched target ref as `base`. urzua reads its configuration, its authority table and each record's
  committed state at that commit, so editing them in the work tree does not change urzua's verdict.
  This restates (e) for `urzua judge` only. A check run through `check --stdin-path` still finds its
  context in the work tree. The verdict stays steering, as decision 1977 holds it.

## Open questions

None is open. (a) to (e) are settled (Decided so far).

## Non-goals

- Running tests, builds or any check that executes the change's code in session.
- Keeping session state: answers, receipts and retries are the harness's.
- Judging Bash writes before they land (RFC-12).
- Stopping an agent that works against the gate. That is RFC-1's optional hardened profile (§1,
  "Threat model").
- Counting approvals, or reading a chat answer in CI (RFC-11).
- Judging a pull request's decider verdict through `garita run`: a change can add a check that
  alters what a native check reads, so that verdict belongs in a CI job that runs no code from the
  change.

## References

- RFC-1 §2 (scopes), §3 (checks), §5 (output, extended contract) and §7 (surfaces).
- RFC-2 §1 (the adapter interface), §3 (parse and crashes) and §6 (native tools).
- RFC-3 §3 (policy) and §6 (`risk`).
- RFC-1 §1: fail closed on garita, fail open on infrastructure, and the threat model.
- RFC-12, merged as a Draft in #93 (MILE-7 finishes it): the policy source, the mode table, binding
  and the session answer.
- RFC-11, merged as a Draft in #89 and amended by decision 784 in #103: approvals belong to the
  forge.
- `rust/crates/garita-core/src/adapter/invoke.rs`: the invoke half, which gains the input.
- agent-cli-kit RFC-1 and RFC-3: the contract a native tool meets.
- agent-cli-kit RFC-7: the query document, the verdict, the judge report and the needs finding.
