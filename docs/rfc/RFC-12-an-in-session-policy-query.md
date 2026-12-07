---
Stable-Id: 01M8SRHVGWTKRQ61MZG8198A32
Status: Draft
Date: 2026-12-01
Author: beauwilliams
---
# 12 — An in-session policy query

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
4. **Canonical paths and links,** resolved by the harness and checked by garita.
5. **A migration** from urzua's path list to garita's policy, with the stricter of the two winning
   until parity is shown.

Where this record puts a requirement on the agent harness, garita checks what it can and answers
`refuse` when the check fails; a client that cannot meet a requirement garita cannot check treats
the write as `refuse`. "The harness" below is the agent harness.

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
garita policy --git-dir <dir> --work-tree <dir> --root-id <dev>:<ino> --base <oid> --path <p>...
```

A command of its own, not a flag on `risk`: `risk` judges a change and gives one class with
`pass` or `not-run`; `policy` judges paths that need not exist and gives one answer per path.
Keeping them apart leaves `risk`'s report and its consumers unchanged. It reads git objects and
`lstat`s the paths asked, writes nothing, and `describe` declares it safe.

**What the harness pins.** Per repository, at the first query the session makes in it, the harness
records what the session cannot change afterwards, and passes it on every later query there. A
session can touch several repositories, so these are not pinned at session start. Before that first
query, Bash may already have acted on the repository, moving its root, its `.git` or its refs;
that window is an accepted risk (open question 7).

**Which repository a path is in.** A path inside a pinned work tree is judged in that repository,
the innermost pinned one when they nest. A `.git` file or directory found under a pinned work tree
never starts a new pin: every path under it is `refuse` (row 2), unless the tip records a submodule
there, which the harness pins as a repository of its own and asks in.

- `--git-dir` and `--work-tree`, resolved once. A linked worktree's `.git` is a file naming the git
  dir; pinned, a rewritten `.git` cannot point garita at another repository's policy.
- `--root-id`, the work tree root's `(st_dev, st_ino)`. garita refuses every path when the root's
  `lstat` differs or any ancestor of the root is a symbolic link, so a root that Bash moved or
  replaced is never judged in place of the one the harness pinned.
- `--base`, the target branch's tip as a full commit id. The remote's URL and the target branch
  come from the forge or from the harness's own configuration, read at session start, never from
  the repository. The harness runs `git ls-remote <url> refs/heads/<target>` and fetches the tip
  with that URL, outside the repository, with `GIT_CONFIG_NOSYSTEM=1` and
  `GIT_CONFIG_GLOBAL=/dev/null`, so neither `git remote set-url` nor an `insteadOf` rewrite reaches
  it. A ref name is refused: the session can push its own branch, retarget `origin/HEAD` with
  `git remote set-head`, or change an upstream with `git branch -u`. With no URL or target for the
  repository, or a tip that cannot be read or fetched, offline included, every write to the
  repository is `refuse`, documentation too (open question 8).
- Its own hook configuration, read once at session start. Later edits to it are ignored for the
  session.

**How garita reads.** Through a private git dir of its own, built as `git/isolated.rs` builds one,
with the repository's object directory as its only alternate, so the repository's config,
`info/grafts` and `shallow` are never read. It runs git with `GIT_NO_REPLACE_OBJECTS=1`,
`GIT_NO_LAZY_FETCH=1` and `-c core.commitGraph=false`, and with the variables `isolated.rs` clears
removed. A git older than 2.45, which ignores `GIT_NO_LAZY_FETCH`, makes every path `refuse`. A
missing object is unreadable, never fetched. The session can write to the object store, and git
does not check a blob's or a subtree's hash on read, so garita reads the commit, each tree on the
way to `.garita/config.yaml` and the blob itself one at a time, hashes each with the repository's
object format, and treats any mismatch or unexpected type or mode as unreadable. `git merge-base`
walks parents it does not hash either, so the merge base it returns counts only once garita reaches
it from `--base` through commits whose hashes it checked; otherwise the policy is unreadable.

**Which policy.** The one RFC-3 §3 judges a change by, as amended in PR #92 (merged): the `risk`
sections at the merge base of HEAD with `--base` and at `--base` itself, combined per field, with
the same rules for a mismatch. The merge base is an ancestor of the pinned tip, so the session can
choose an older policy but never one outside the target's history, and the tip's half of the
combination covers that. The working tree, the index and HEAD's own configuration are never read, so editing or
committing `.garita/config.yaml` changes nothing a query sees until the edit is on the target.

- **Only the merge base declares `risk:`:** its policy applies (#92).
- **Only the tip declares it, or either side is unreadable:** the class is unreadable (#92).
- **Neither declares it:** no policy. `class` is `null`, `source` is `no-policy`, and `mode`
  follows the table below, so only its refusal rows apply. Adopting garita therefore needs a
  person in session: writing `.garita/config.yaml` matches a built-in protected pattern (row 4),
  though CI, with no policy yet, would need none.
- **No merge base:** the class is unreadable, as RFC-3 §3 as amended in #92 makes it, so every path
  is `refuse` (row 3). The alternative, the tip's policy alone, is open question 5.

**The output,** one JSON object, as every garita command prints (RFC-1 §5):

```json
{
  "schema_version": 1,
  "status": "pass",
  "policy": {
    "tip": "<commit>", "merge_base": "<commit>",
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

With no merge base, `merge_base` is `null` and every path is `refuse` (open question 5).

- `class`, `source`, `needs_person` and `matched_by` mean what they mean in RFC-3 §6, for one
  path. `source` is `base-unreadable` when the class is unreadable, with `class` `null`. `folded`
  is `true` when the entry came from the folded match (§3).
- **`reason`** names the row of the table below that decided `mode`: `not-canonical`, `git-dir`,
  `unreadable`, `built-in-protected`, `needs-person`, `ask` or `no-person-needed`. A consumer
  acts on `mode` alone: `needs_person: false` beside `mode: refuse` is a refusal.
- **`mode`** is what the harness does before the write. The first row that applies decides:

| # | The path | `mode` |
|---|---|---|
| 1 | Not canonical (§4): absolute, an empty, `.` or `..` segment, a `\` or NUL, a symbolic link in any existing component, a file with more links than the paths asked for it, or a root whose identity differs from `--root-id` | `refuse` |
| 2 | A segment that names the git dir (below), or a path under a `.git` found below the root that is no submodule at the tip | `refuse` |
| 3 | The class is unreadable | `refuse` |
| 4 | It matches a built-in protected pattern (RFC-3 §3), whatever `session` says, while open question 1 stands | `refuse` |
| 5 | `needs_person` is `true`, and `session` is `refuse` or omitted | `refuse` |
| 6 | `needs_person` is `true`, and `session` is `ask` | `ask` |
| 7 | `needs_person` is `false`, or there is no policy | `allow` |

  `needs_person` and `session` are combined across the two policies and the two matches (§3):
  `needs_person` if any says so, `refuse` if any says so. `enforce: false` does not change `mode`,
  as it does not change `garita/needs-person` (RFC-11, §6).
- **The git dir, row 2.** A segment names it when, after removing the code points HFS+ ignores,
  NFC, case folding, cutting at the first `:` (an NTFS stream), and stripping trailing dots and
  spaces, it equals `.git` or `git~1`. This mirrors git's own `verify_path` with
  `core.protectHFS` and `core.protectNTFS`, at any depth: `.git`, `.GIT/hooks/x`, `.git./config`,
  `GIT~1/x` and `sub/.git/x` are all refused. git tracks nothing there, and a hook written there
  runs code.
- **The gate covers write tools only.** It judges Write, Edit, MultiEdit, NotebookEdit and the
  `mcp__` tools before they write; a MultiEdit is one query with a `--path` per file. It is not a
  boundary against Bash, which writes before anything judges it. CI is the boundary for tracked
  paths only: it never sees the git dir or untracked files.
- **Bash writes.** The harness learns which paths a Bash command wrote by comparing, before and
  after the command, the work tree with ignored files, the git dir's `config`, `hooks/` and
  `info/`, and its own configuration. That misses a write undone before the command ends, a write
  by a process the command left running, and anything outside what it compares. The harness stops
  the session when a written path matches a built-in protected pattern (folded, §3), has a segment
  naming the git dir, or is its own configuration, whatever row decides its `mode`. On any other
  path whose `mode` is not `allow` it reports the write and goes on, since Bash routinely writes
  such files (a lockfile, a changelog); that is an accepted risk, for the maintainer to confirm
  (open question 6).
- **Anything else is `refuse`.** A `status` other than `pass`, a missing or malformed flag, a path
  missing from `paths`, a `mode` the client does not know, or no answer within its ceiling, is
  `refuse` for every path asked. The harness's `on_unjudged: deny` already does this; the record
  states it so that a second client does the same.

**Latency.** The query reads two configuration blobs with one `git cat-file --batch` and one
`git merge-base`, `lstat`s each path's components, and matches in memory. The budget is 100 ms for
up to 100 paths on a local repository, measured in a benchmark. garita stops at 10 s and answers
`not-run`, well inside the harness's 120 s ceiling.

**The contract.** The query's shape is garita's extended contract (RFC-1 §5) until a second tool
answers the same question. Then it is proposed to agent-cli-kit as a profile: a per-path answer
with `path`, `mode` (`allow`, `ask`, `refuse`), `needs_person` and an opaque `matched_by`, the
pinned inputs, and the rule that anything unknown is `refuse`. The kit owns that profile; garita
implements it. agent-cli-kit's contracts RFC, being drafted, is where that profile is proposed.

### 2. `ask` gates the session only

- **Who may answer.** The harness accepts an answer only from the host's prompt or question tool,
  as reported by the host; never a message, file or other tool's output. The harness, not the
  agent, renders the question: the path and the sha256 being approved. With no person attached to
  the session, `ask` is `refuse` (open question 9). This is required before `session: ask` is
  enabled (Phase 3).
- **What the harness binds.** The answer is bound to the repo-relative path and the sha256 of the
  full file the write leaves, optionally with its git blob id; for an edit, that is the file after
  the edit. The harness verifies the bytes written equal the bytes hashed (§4). A different
  content, path or answer from `garita policy` needs a new answer. There is no tree id in a
  session.
- **What it never does.** It never counts as a forge approval and never fills a review seat
  (decision 643, RFC-11 §8). garita neither reads nor records it.
- **CI is unchanged.** The change still needs `needs_person` met through the forge: code-owner
  review and `garita/needs-person` (RFC-11, §3 and §6).

Signed attestation of a chat answer is on hold, and this record proposes none.

### 3. Case folding and NFC

garita matches each path twice, in CI and in session, for `match`, `protected` and the built-ins
alike: exactly, as today, and folded: the path folds whole and each literal run of the pattern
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

### 4. Canonical paths and links

- **The harness canonicalises before it asks.** It converts `\` to `/`, resolves every symbolic
  link in the path and its parents, and asks with the canonical on-disk path, made repo-relative.
  That also turns NTFS trailing-dot, 8.3 and stream forms into the file's real name. A target
  outside the work tree is `refuse`. When it resolved a link, it asks with the path as written
  too, and the stricter answer holds.
- **garita checks it.** It `lstat`s each existing component of each path under the pinned work
  tree, and a symbolic link anywhere is `refuse` (row 1).
- **Hard links.** For a file with `st_nlink` above 1, the harness asks with every repo-relative
  path it finds for it. When it cannot list them all within the latency budget, the write is
  `refuse`. garita groups the paths asked by device and inode, and refuses a file whose group is
  smaller than its `st_nlink` (row 1). Every path in a group takes the strictest answer among
  them, since a write through one lands in all.
- **The write.** The host, not the harness, performs the write, so the harness checks on both
  sides of it:
  - *before:* it canonicalises the path and asks (`PreToolUse`);
  - *after:* it checks the canonical path again (`PostToolUse`): not a symbolic link in any
    component, `st_nlink` 1 or no more than the count judged, and the sha256 of the bytes on disk
    equal to what was judged;
  - *on a mismatch:* it reports and stops the session.

  NotebookEdit and the `mcp__` tools do not give the bytes before the write. For them `ask` is
  `refuse`, since there is nothing to bind; after the write the harness hashes the file on disk
  and asks again, and stops the session on any answer but `allow`. When the host skips
  `PostToolUse` because a call failed, the harness checks that call's paths before the next tool
  call.

  The after check catches a link or an extra hard link still in place, and content other than what
  was judged. It misses a link swapped in and back out between the checks, and the write that went
  through it. That window is an accepted risk (open question 7). A
  harness that performs its own writes closes it instead: it writes with no symbolic link
  followed in any component (`openat2` with `RESOLVE_NO_SYMLINKS`, or `O_NOFOLLOW` per component),
  through a temporary file in the same directory renamed over the target, serialised against its
  Bash tool.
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

## Open questions

As of 2026-12-02 the maintainer has answered none of the nine. Each is carried forward with a
default that fails closed, which holds until it is answered, and the phase it blocks. A question
that blocks no phase has no phase building on its default.

1. **`ask` on built-in protected paths.** Whether a class's `session: ask` reaches `.garita/**`
   and the CI workflows. Default: those paths are always `refuse` in session (row 4). Blocks:
   Phase 3.
2. **A symbolic link's target in CI.** Whether a change that adds or retargets a symbolic link
   takes the class of its target as well as its own path, and the highest class when the target
   leaves the repository. Default: it does. Blocks: no phase of this record builds it; it changes
   `garita risk`.
3. **Full or simple case folding.** Full folding (`ß` to `ss`) matches more than simple folding and
   no filesystem folds the same way. Default: full, which matches more. Blocks: Phase 1 (§3).
4. **A target that moves.** The tip is pinned at a repository's first query, and the target
   branch may move during a long session. Whether the harness re-reads it. Default: the pin holds
   for the session; a policy tightened since is enforced in CI, which reads the tip at its own
   time. Blocks: no phase.
5. **No merge base.** Whether every path is `refuse`, as RFC-3 §3 as amended in #92 makes a change
   with no merge base unreadable, or the tip alone judges. Default: `refuse` for every path (row 3),
   which follows #92. The alternative may allow a write CI later sends to a person, never one CI
   would pass without a person. Blocks: Phase 1.
6. **After a Bash write.** The record reports a Bash write to a non-`allow` path whose mode comes
   from its class, and stops the session only for built-in protected paths, `.git` segments and
   the harness's own configuration (§1). This relaxes a fail-closed choice: such a write is caught
   only in CI. The alternatives are stopping on every non-`allow` path, or reverting the write and
   refusing it. For the maintainer to confirm. Blocks: Phase 2, step 4 (removing urzua's `paths:`).
7. **The windows a hook leaves.** Bash can act on a repository before its first query pins it, and
   between a write's `PreToolUse` and `PostToolUse` checks (§4). Both are accepted risks, bounded
   here, not fixed. For tracked paths CI is the boundary. For the git dir and untracked harness
   configuration there is none: CI never sees them, and stopping the session leaves a planted file
   in place. For the maintainer to confirm, or to require a harness that performs its own writes.
   Blocks: Phase 2, step 4.
8. **Where `--base` comes from offline.** `git ls-remote` needs the network, so offline every
   write is `refuse`, documentation included. The alternative is a remote-tracking ref read before
   the session's first tool call, which is stale when the remote moved and wrong when an earlier
   session moved it. Default: `refuse`, for the maintainer to decide. Blocks: Phase 1, step 1
   (the harness client beside urzua's gate).
9. **A host where an agent can answer.** Some hosts let a subagent or a tool answer the question
   tool, or cannot report who answered. Whether such a host may use `ask`. Default: `refuse`.
   Blocks: Phase 3.

## Non-goals

- Counting approvals or reading a chat answer in CI.
- Judging Bash writes before they land. The session gate is not a boundary against Bash; CI is.
- Deciding who answers `ask`, beyond requiring the host's prompt or question tool.
- Reading the forge's approvals. `garita policy` reads none; the one reader of GitHub's computed
  approvals for content-based needs is garita's, by decision 784, in RFC-11, not here.

## References

- RFC-1 §2 (base candidates), §5 (output, extended contract) and §7 (surfaces).
- RFC-3 §3 (policy, matching, protected paths) and §6 (`risk`, `garita risk`), with the amendment
  in PR #92 (https://github.com/urzuahq/garita/pull/92), merged: the policy at the merge base and
  the tip.
- RFC-9 §2: the built-in protected set.
- RFC-10 §2 and §3: the matcher's inputs and the reference function.
- RFC-11, Draft, merged in PR #89 (https://github.com/urzuahq/garita/pull/89): approvals belong to
  the forge, `garita/needs-person`, and chat approvals (§8). Its amendment for decision 784 (MILE-6)
  has not landed, so its section numbers may move.
- `rust/crates/garita-core/src/glob.rs`, `rust/crates/garita-core/src/risk.rs` and
  `rust/crates/garita-io/src/git/isolated.rs`.
- git's `verify_path`, `core.protectHFS` and `core.protectNTFS`.
