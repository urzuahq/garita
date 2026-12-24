---
Stable-Id: 01M8SRHVGWTKRQ61MZG8198A32
Status: Draft
Date: 2026-12-01
Author: beauwilliams
---
# 12 — An in-session policy query

> Amended 2026-12-09, in answer to "garita RFC-12/13: treat the session gate as steering, not a
> boundary?": "a" (decision 1977): the session gate is steering. The policy is read from the
> fetched target ref; the pins and the race-window checks are dropped; offline, the last fetch is
> used with an `info` finding; when garita cannot answer, the write is allowed with a warning; and
> a Bash write to a path that is not `allow` is reported with a `next_action` and never ends the
> session. RFC-1's threat model (decision 1974) puts the one boundary at the forge's required
> review on protected paths. See Decided so far. This record stays a Draft.

## Summary

garita owns which paths need a person, in CI and in the agent's session (the maintainer's ruling
of 2026-12-01). Today the session gate is a list in urzua's configuration, and CI judges with
garita's policy, so the two can disagree. This RFC proposes:

1. **A read-only query,** `garita policy`, that answers per path, with no diff and no checks run:
   the path's class, `needs_person`, what matched it, and a `mode` the agent harness acts on before
   a write lands. The harness seam is explicit inside the host tool now and becomes a component of
   its own after `garita judge` (decision 785 (a)).
2. **A session answer that gates the session only.** A person's chat answer in `ask` mode is bound
   to the path and the sha256 of the resulting file. It never fills a forge review seat (decision
   643, "c: GitHub counts").
3. **Matching that folds Unicode case and normalises to NFC,** everywhere, so `.Agent/x`, which
   lands on `.agent/x` on a case-folding filesystem, is judged as `.agent/x`. This amends RFC-3
   and RFC-10, so it is the maintainer's.
4. **Canonical paths,** resolved by the harness and checked by garita.
5. **A migration** from urzua's path list to garita's policy, with the stricter of the two winning
   until parity is shown.

**The session gate is steering, not a boundary.** It is advice an honest agent follows: before a
write, it tells the agent what the write will need, so the agent does not do work that CI or a
reviewer turns back. The one boundary is the forge's required review on protected paths (RFC-1 §1,
"Threat model"; RFC-11 §3). Hooks and CI steer and detect, as this gate does. "The harness" below
is the agent harness.

A follow-up record, "Judging a proposed edit", extends this query to content and adapters.

## Amends

- **RFC-3 §3, "Matching is deterministic".** Paths and patterns are matched exactly and after NFC
  normalisation and Unicode case folding, and the two results combine per field (§3). Amended
  2026-12-07 (decision 1058).
- **RFC-3 §3, a class's fields.** A class gains `session: refuse | ask`, `refuse` when omitted
  (§1).
- **RFC-10 §2 and §3.** The reference function matches as §3 says, and the inputs gain an
  upper-case letter, and the glob tests gain a precomposed and decomposed pair and non-ASCII folds
  (§3). Amended
  2026-12-07 (decision 1058).
- **RFC-1 §7, "Agent hook".** The surface gains a `PreToolUse` hook on the agent's file-writing
  tools that runs `garita policy` (§1).

The maintainer decided on 2026-12-02 (decision 1058) to amend RFC-3 §3 and RFC-10 §2 and §3 for
case folding, and both are amended 2026-12-07. The folding part of Phase 1 (§3), with its case and
NFD fixtures, and the folding bullet of MILE-9, the `garita policy` milestone, build on them.

## Motivation

**Two lists for one question.** urzua's configuration names the paths an agent may not write
without a person, as `authority: {paths, by: group}`. garita's `risk` section names the paths whose
change needs a person in CI. Each repository keeps both, they are written by hand, and nothing
checks that they agree. A path urzua gates and garita does not merges with no review; a path
garita guards and urzua does not is written in session and refused only in CI, after the work is
done.

**`garita risk` answers the wrong question for a session.** It judges a change: the paths a diff
against the merge base touches, and one class for all of them (RFC-3 §6). Before a write there is
no diff yet, the harness asks about one path at a time, and it needs an answer in well under a
second.

**garita's matcher is case-sensitive.** `glob::matches` compares characters exactly; only the
`.tla` and `.qnt` built-ins spell both cases with classes (`risk.rs:12`). urzua's gate matches
case-insensitively. On macOS and Windows a write to `.Agent/settings.json` lands on
`.agent/settings.json`, and garita would judge it by a path no rule names.

## Proposal

### 1. The query

```
garita policy --work-tree <dir> --base <ref> [--offline] --path <p>...
```

A command of its own, not a flag on `risk`: `risk` judges a change and gives one class with
`pass` or `not-run`; `policy` judges paths that need not exist and gives one answer per path.
Keeping them apart leaves `risk`'s report and its consumers unchanged. It reads git objects and
`lstat`s the paths asked, writes nothing, and `describe` declares it safe.

**Which repository.** `--work-tree` is the work tree that holds the paths asked, the innermost when
work trees nest, and garita finds its git dir as git does. A `.git` file or directory found below
it, where the target records no submodule, makes every path under it `refuse` (row 2). A submodule
is a repository of its own, asked in with its own `--work-tree`.

**Where the policy comes from: the fetched target ref.** The harness fetches the target branch
from the repository's remote (`git fetch origin <target>`) when the session first queries the
repository, and may fetch again later. The target is the branch the forge names for the session's
pull request, else the base RFC-1 §2 picks. `--base` names the fetched ref by its remote-tracking
name without the `refs/remotes/` prefix, such as `origin/main`, or gives its full commit id; HEAD, a
local branch, a full ref name and other revisions are a `usage` error. Without `--path`, the request
is the agent-cli-kit document on stdin, whose `base` is a commit, so the harness resolves the ref
before asking. `--work-tree` defaults to the work tree holding the current directory. Nothing is
pinned: each query reads the ref as it stands, so a target that moved is seen after the next fetch.

- **Offline.** When the fetch fails, the harness passes `--offline` with the ref as last fetched.
  garita answers from it and adds an `info` finding, `policy-stale`, naming the commit it read.

**Which policy.** `.garita/config.yaml` at the fetched target ref, read with `git cat-file`. The
working tree, the index and HEAD are never read, so an edit to `.garita/config.yaml` changes no
answer until it is on the target. CI differs: it judges a change by the stricter of the policy at
the merge base and at the tip (RFC-3 §3, as amended in PR #92). A policy loosened on the target
since the branch began can therefore allow a write in session that CI then sends to a person. That
is detection working as RFC-1's threat model expects.

- **The target declares `risk:`:** its policy applies.
- **It declares none:** no policy. `class` is `null`, `source` is `no-policy`, and `mode` follows
  the table below, so only its refusal rows apply. Adopting garita therefore needs a person in
  session: writing `.garita/config.yaml` matches a built-in protected pattern (row 4), though CI,
  with no policy yet, would need none.
- **It is broken:** the file does not parse, fails its schema or holds an unknown key. That is
  garita's own configuration, which RFC-1 §1 fails closed on, so the class is unreadable and every
  path is `refuse` (row 3). Amended 2026-12-23 (BUG-10): a file over 1 MiB, or a commit or tree over 16 MiB on the way to it,
  counts as broken too: the object store is writable in session, so an oversized object must not
  allow (BUG-10).
- **It cannot be read:** a missing object, or git failing. That is infrastructure, which RFC-1 §1
  fails open on. `class` is `null`, `source` is `not-read`, rows 1, 2 and 4 still apply, and
  otherwise the path is `allow` (row 7), with a `warning` finding, `policy-not-read`, saying why. A
  full commit id the repository does not hold is answered this way.
- **The ref is not fetched:** a `--base` name with no ref under `refs/remotes/` answers `not-run`
  with `error.kind` `environment` and a `next_action` to `git fetch <remote> <branch>`. The harness
  allows with a warning, as for any `environment` not-run (below), and rows 1, 2 and 4 are not
  applied until it fetches.

**The output,** one JSON object, as every garita command prints (RFC-1 §5):

```json
{
  "schema_version": 1,
  "status": "pass",
  "policy": {
    "tip": "<commit>",
    "paths": [
      { "path": ".agent/settings.json", "class": "guarded", "source": "matched",
        "needs_person": true, "mode": "refuse", "reason": "needs-person",
        "matched_by": [ { "pattern": ".agent/**", "class": "guarded", "folded": false } ] },
      { "path": "docs/guide.md", "class": "routine", "source": "matched",
        "needs_person": false, "mode": "allow", "reason": "no-person-needed",
        "matched_by": [ { "pattern": "docs/**", "class": "routine", "folded": false } ] }
    ]
  }
}
```

- `class`, `source`, `needs_person` and `matched_by` mean what they mean in RFC-3 §6, for one
  path. `source` is `base-unreadable` when the policy is broken and `not-read` when it could not be
  read, with `class` `null` in both. `folded` is `true` when the entry came from the folded match
  (§3).
- **`reason`** names the row of the table below that decided `mode`: `not-canonical`, `git-dir`,
  `unreadable`, `built-in-protected`, `needs-person`, `ask`, `not-read` or `no-person-needed`. A
  consumer acts on `mode` alone: `needs_person: false` beside `mode: refuse` is a refusal.
- **`mode`** is what the harness does before the write. The first row that applies decides:

| # | The path | `mode` |
|---|---|---|
| 1 | Not canonical (§4): absolute, an empty, `.` or `..` segment, a `\` or NUL, or a symbolic link in any existing component | `refuse` |
| 2 | A segment that names the git dir (below), or a path under a `.git` found below the root that is no submodule at the tip | `refuse` |
| 3 | The policy at the target is broken | `refuse` |
| 4 | It matches a built-in protected pattern (RFC-3 §3), whatever `session` says, while open question 1 stands | `refuse` |
| 5 | `needs_person` is `true`, and `session` is `refuse` or omitted | `refuse` |
| 6 | `needs_person` is `true`, and `session` is `ask` | `ask` |
| 7 | `needs_person` is `false`, there is no policy, or the policy could not be read | `allow` |

  `needs_person` and `session` are combined across the two matches (§3): `needs_person` if either
  says so, `refuse` if either says so. `enforce: false` does not change `mode`,
  as it does not change `garita/needs-person` (RFC-11, §6).
- **The git dir, row 2.** A segment names it when, after removing the code points HFS+ ignores,
  NFC, case folding, cutting at the first `:` (an NTFS stream), and stripping trailing dots and
  spaces, it equals `.git` or `git~1`. This mirrors git's own `verify_path` with
  `core.protectHFS` and `core.protectNTFS`, at any depth: `.git`, `.GIT/hooks/x`, `.git./config`,
  `GIT~1/x` and `sub/.git/x` are all refused. git tracks nothing there, and a hook written there
  runs code.
- **The gate covers write tools only.** It judges Write, Edit, MultiEdit, NotebookEdit and the
  `mcp__` tools before they write; a MultiEdit is one query with a `--path` per file. Bash writes
  before anything judges it, so a Bash write is reported after it lands (below).
- **Bash writes.** The harness learns which paths a Bash command wrote by comparing, before and
  after the command, the work tree with ignored files, the git dir's `config`, `hooks/` and
  `info/`, and its own configuration. It misses a write undone before the command ends, a write by
  a process the command left running, and anything outside what it compares; that is detection,
  not a boundary. For each written path whose `mode` is not `allow`, protected paths and the git
  dir included, the harness reports the write to the agent with a `next_action`: undo the write, or
  keep it and leave it to the review the path needs. A write to the harness's own configuration is
  reported the same way, with a `next_action`, even when that configuration lies outside the work
  tree. The session goes on.
- **When garita cannot answer.** RFC-1 §1 splits this, and the session follows it. The client
  reads a `not-run` by its `error.kind` (RFC-1 §5):
  - `environment` is infrastructure, and the harness allows the write with a warning. It covers a
    git that fails, the 10 s ceiling, which garita reports as `environment`, and a directory that
    is not a git repository, where the warning's `next_action` is to run inside a repository.
  - `usage`, `config` and `internal` are a broken request, configuration or garita, which RFC-1 §1
    fails closed on: `refuse`.

  No answer within the client's ceiling is infrastructure too: allow with a warning. No garita on
  the machine is a broken install: `refuse`. So is an answer the client cannot read, a path missing
  from `paths` or a `mode` it does not know. The harness's `on_unjudged: deny` changes to allow
  with a warning for the infrastructure cases; the record states it so that a second client does
  the same.

**Latency.** The query reads one configuration blob with one `git cat-file`, `lstat`s each
path's components, and matches in memory. The budget is 100 ms for up to 100 paths on a local
repository, measured in a benchmark. garita stops at 10 s and answers `not-run` with
`error.kind` `environment`, which the harness reads as allow with a warning (below), well inside
its 120 s ceiling.

**The contract.** The query's shape is garita's extended contract (RFC-1 §5) until a second tool
answers the same question. Then it is proposed to agent-cli-kit as a profile: a per-path answer
with `path`, `mode` (`allow`, `ask`, `refuse`), `needs_person` and an opaque `matched_by`; the
rule that no answer for infrastructure is allow with a warning; and the rule that a word the
client does not know is `refuse`. The kit owns that profile; garita implements it. agent-cli-kit's
contracts RFC, being drafted, is where that profile is proposed.

### 2. `ask` gates the session only

- **Who may answer.** The harness accepts an answer only from the host's prompt or question tool,
  as reported by the host; never a message, file or other tool's output. The harness, not the
  agent, renders the question: the path and the sha256 being approved. With no person attached to
  the session, `ask` is `refuse` (open question 9). This is required before `session: ask` is
  enabled (Phase 3).
- **What the harness binds.** The answer is bound to the repo-relative path and the sha256 of the
  full file the write leaves, optionally with its git blob id; for an edit, that is the file after
  the edit. A different content, path or answer from `garita policy` needs a new answer. There is
  no tree id in a session.
- **What it never does.** It never counts as a forge approval and never fills a review seat
  (decision 643, RFC-11 §8). garita neither reads nor records it.
- **The forge still decides.** The change still needs `needs_person` met through the forge:
  code-owner review and `garita/needs-person` (RFC-11, §3 and §6). That review is the boundary.

Signed attestation of a chat answer is on hold, and this record proposes none.

### 3. Case folding and NFC

garita matches each path twice, in CI and in session, for `match`, `protected` and the built-ins
alike, and for `test-weakening`'s `tests` and `expected` (added 2026-12-24, decision 5078: "(A)
Weakened-tests lists only"; a check's `globs`, `exclude` and regenerated `paths` still match exactly): exactly, as today, and folded: the path folds whole and each literal run of the pattern
folds, to NFC after Unicode full case folding, and a class matches any character of the same fold.
In the folded arm, a path segment it cannot spell within its budgets, or that holds U+0345 or a
character whose decomposition never recomposes, matches any pattern segment in its position, and a
pattern whose matching work runs out matches the path; both fail closed. A one-to-many fold against
`?` or a class, such as `ß` against `stra?e`, is not caught, nor is a pattern letter holding U+0345
(`ᾀ`) against a path that orders a mark between its parts.

- **The two results combine per field,** as #92 combines two policies: the class the policy's order
  ranks higher, `needs_person` if either says so, the larger `approvals` and `requires`,
  `author_counts` only if both allow it, `refuse` over `ask`, and for `evidence` the intersection
  of what both accept. RFC-3's two-policy combination intersects `evidence` the same way (amended
  2026-12-07); the engine does not use per-class `evidence` yet. Taking the higher class
  alone is not enough: classes are ordered by their place in the list, not by `approvals`, so in
  `[core {approvals: 1}, bulk {approvals: 0}]` the higher class needs no person. Per field, the
  result never asks for less than the exact match does. Folding alone could: a path that matched
  nothing took `default`, and its folded spelling may match a lower rule.
- **Folded tokens.** Escaped literals fold like any other. In the folded arm, `?` and a character
  class each consume one character of the folded path, and a class accepts it when it accepts any
  character with the same single-character fold. A character whose fold is several characters
  (`ß` to `ss`) is matched as those characters; the exact arm still matches `?` against `ß`.
- **Why everywhere.** git on Linux can hold both `.agent/x` and `.Agent/x`; a checkout on a
  case-folding filesystem writes both to one file. Folding only in session would let CI pass a path
  the session would refuse.
- **The built-ins stay as written.** `**/*.[tT][lL][aA]` folds to the same matches as `**/*.tla`.
- **Tests.** RFC-10's exhaustive tests gain an upper-case letter in the alphabet and a property that the
  folded result never asks for less than the exact one. The unit tests in `glob.rs` gain a
  precomposed and decomposed pair (`é`, U+00E9, and `e` U+0301), U+212A KELVIN SIGN folding to `k`,
  and `ß` against `ss` and `SS`. The folding tables are tested, not proved.

### 4. Canonical paths

- **The harness canonicalises before it asks.** It converts `\` to `/`, resolves every symbolic
  link in the path and its parents, and asks with the canonical on-disk path, made repo-relative.
  That also turns NTFS trailing-dot, 8.3 and stream forms into the file's real name. A target
  outside the work tree is `refuse`. When it resolved a link, it asks with the path as written
  too, and the stricter answer holds.
- **garita checks it.** It `lstat`s each existing component of each path under the work tree, and
  a symbolic link anywhere is `refuse` (row 1).
- **The write.** The host performs the write after the query, and the harness does not check the
  path again after it. A link or a hard link swapped in between, or a file reached through a hard
  link, is the optional hardened profile's concern (RFC-1 §1): git stores no hard links, and an
  honest agent does not plant them.
- **Write tools that give no bytes first.** NotebookEdit and the `mcp__` tools are judged by path
  before the write. For them `ask` is `refuse`, since there is no content to bind.
- **CI judges each path alone.** git stores no hard links, and stores a symbolic link as a blob
  holding its target, so in CI each path a change touches is judged by itself (open question 2).

### 5. Migration

| Step | What | Done when |
|---|---|---|
| 0 | Each repository's garita policy names every path urzua's `authority.paths` gates, in `risk.protected` or a `match` rule to a class with `approvals` of 1 or more. A component prefix `p` becomes `p` and `p/**`. The forge's CODEOWNERS covers them (RFC-11, §3) | Every gated path is in the repository's policy. garita's built-ins cover only `.garita/**`, `.github/workflows/**` and the spec files, so without this step garita is no superset |
| 1 | The harness runs a garita client beside urzua's gate. Both answer; the stricter wins | Every repository's sessions query both |
| 2 | A parity fixture per repository: for every path urzua gates, a child path, a case variant, an NFD spelling, NTFS (`x.`, `GIT~1`) and HFS+ (ignorable code point) spellings, and a write through a symlinked parent, `garita policy` gives `needs_person: true` and a `mode` at least as strict, ordered `allow` < `ask` < `refuse` | The fixture passes in each repository's CI, and §3 and §4 are built |
| 3 | `garita risk`, with `garita/needs-person` (RFC-11), is the forge's required check for paths | `garita doctor` is clean on the rules RFC-11 lists |
| 4 | The maintainer removes `paths:` from urzua's configuration; urzua's own ADR is amended on urzua's side. The harness's own hook configuration stays in each repository's policy and stays refused by the harness itself, as a built-in of its own | One source of path policy remains |
| 5 | `ask` mode: classes may set `session: ask`, once §2's rule on who may answer is built | The maintainer enables it per class |

Step 2 needs §3: urzua matches case-insensitively, so parity on a case variant fails until garita
folds too. urzua folds case but does not normalise to NFC, so on an NFD spelling garita's match is
stricter than urzua's, which parity allows. Step 0 is per repository: a repository whose policy
already lists the gated paths has done it.

## Phases

- **Phase 1:** `garita policy` with `refuse` and `allow` only; §3 in the matcher, with RFC-10's
  exhaustive tests and the `glob.rs` tests updated; migration steps 0 to 2.
- **Phase 2:** steps 3 and 4.
- **Phase 3:** step 5, `session: ask`.

## Decided so far

Decided by the maintainer on 2026-12-09, in answer to "garita RFC-12/13: treat the session gate as
steering, not a boundary?": "a) Steering: read the policy from the fetched target ref; drop the
pins and race-window checks; offline uses the last fetch with an info finding; a check that can't
run gives allow plus a warning (RFC-1's fail-open on infrastructure); a Bash write to a protected
path is reported with a next_action, not session-ending" (decision 1977):

- **The session gate is steering** (Summary). It is advice an honest agent follows. The one
  boundary is the forge's required review on protected paths (RFC-1 §1, decision 1974).
- **The policy is read from the fetched target ref** (§1), not from the merge base and the tip.
  Nothing is pinned, so a target that moved is seen after the next fetch; this settles open
  question 4. No merge base is read, so open question 5 no longer arises.
- **No pins and no race-window checks** (§1, §4). `--git-dir`, `--root-id`, the tip read with
  `git ls-remote`, the hook configuration read once, the private git dir with its hashed reads, the
  hard-link rules and the check after a write are dropped, and open question 7 with them. Defences
  against an agent working against the gate belong to RFC-1's optional hardened profile.
- **Offline, the last fetch** (§1), with an `info` finding. This settles open question 8.
- **When garita cannot answer for infrastructure, the write is allowed with a warning** (§1), as
  RFC-1 §1 fails open on infrastructure. A broken policy on the target, a missing garita or a
  malformed request is garita's own failure, which RFC-1 §1 fails closed on, and still refuses.
- **A Bash write to a path that is not `allow` is reported with a `next_action`** (§1) and never
  ends the session. This settles open question 6.

## Open questions

Questions 4 to 8 are settled or no longer arise (Decided so far). The rest are carried forward with
a default that holds until the maintainer answers, and the phase each blocks. A question that
blocks no phase has no phase building on its default.

1. **`ask` on built-in protected paths.** Whether a class's `session: ask` reaches `.garita/**`
   and the CI workflows. Default: those paths are always `refuse` in session (row 4). Blocks:
   Phase 3.
2. **A symbolic link's target in CI.** Whether a change that adds or retargets a symbolic link
   takes the class of its target as well as its own path, and the highest class when the target
   leaves the repository. Default: it does. Blocks: no phase of this record builds it; it changes
   `garita risk`.
3. **Full or simple case folding.** Full folding (`ß` to `ss`) matches more than simple folding and
   no filesystem folds the same way. Default: full, which matches more. Blocks: Phase 1 (§3).
9. **A host where an agent can answer.** Some hosts let a subagent or a tool answer the question
   tool, or cannot report who answered. Whether such a host may use `ask`. Default: `refuse`.
   Blocks: Phase 3.

## Non-goals

- Counting approvals or reading a chat answer in CI.
- Judging Bash writes before they land. They are reported after (§1).
- Stopping an agent that works against the gate. That is RFC-1's optional hardened profile (§1,
  "Threat model").
- Deciding who answers `ask`, beyond requiring the host's prompt or question tool.
- Reading the forge's approvals. `garita policy` reads none; the one reader of GitHub's computed
  approvals for content-based needs is garita's, by decision 784, in RFC-11, not here.

## References

- RFC-1 §1 (fail closed on garita, fail open on infrastructure; the threat model), §2 (base
  candidates), §5 (output, extended contract) and §7 (surfaces).
- RFC-3 §3 (policy, matching, protected paths) and §6 (`risk`, `garita risk`), with the amendment
  in PR #92 (https://github.com/urzuahq/garita/pull/92), merged: the policy at the merge base and
  the tip.
- RFC-9 §2: the built-in protected set.
- RFC-10 §2 and §3: the matcher's inputs and the reference function.
- RFC-11, Draft, merged in PR #89 (https://github.com/urzuahq/garita/pull/89) and amended by
  decision 784 in #103: approvals belong to the forge, `garita/needs-person`, and chat approvals
  (§8).
- `rust/crates/garita-core/src/glob.rs` and `rust/crates/garita-core/src/risk.rs`.
- git's `verify_path`, `core.protectHFS` and `core.protectNTFS`.
