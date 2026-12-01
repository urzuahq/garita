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

1. **A read-only query,** `garita policy --path <p>...`, that answers per path, with no diff and
   no checks run: the path's class, `needs_person`, what matched it, and a `mode` the agent
   harness acts on before a write lands.
2. **A session answer that gates the session only.** A person's chat answer in `ask` mode is bound
   to the path and the sha256 of the proposed content. It never fills a forge review seat
   (decision 643, "c: GitHub counts").
3. **Matching that folds Unicode case and normalises to NFC,** everywhere, so `.Claude/x`, which
   lands on `.claude/x` on a case-folding filesystem, is judged as `.claude/x`. This amends RFC-3
   and RFC-10, so it is the maintainer's.
4. **Links resolved by the harness** before it asks.
5. **A migration** from urzua's path list to garita's policy, with the stricter of the two winning
   until parity is shown.

## Amends

- **RFC-3 §3, "Matching is deterministic".** Paths and patterns are compared after NFC
  normalisation and Unicode case folding, and a path's class is the higher of its exact and its
  folded match (§3). Guarded: the maintainer's to accept.
- **RFC-3 §3, a class's fields.** A class gains `session: refuse | ask`, `refuse` when omitted
  (§1).
- **RFC-10 §2 and §3.** The reference function matches as §3 says, and the alphabet gains an
  upper-case letter, so the harnesses reach the folded path (§3). Guarded: the maintainer's to
  accept.
- **RFC-1 §7, "Agent hook".** The surface gains a `PreToolUse` hook on the agent's file-writing
  tools that runs `garita policy` (§1).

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
case-insensitively. On macOS and Windows a write to `.Claude/settings.json` lands on
`.claude/settings.json`, and garita would judge it by a path no rule names.

## Proposal

### 1. The query

```
garita policy --base <ref> --path <p> [--path <p>]...
```

A command of its own, not a flag on `risk`: `risk` judges a change and gives one class with
`pass` or `not-run`; `policy` judges paths that need not exist and gives one answer per path.
Keeping them apart leaves `risk`'s report and its consumers unchanged. It reads git objects and
writes nothing, so `describe` declares it safe.

**Which policy.** The one RFC-3 §3 judges a change by, as amended in PR #92: the `risk` sections at
the merge base of HEAD with the base ref and at the base ref's tip, the stricter winning, under the
same rules for a mismatch. `--base` is required and names the session's target branch as a
remote-tracking ref, such as `origin/main`; a local branch, which the session's own commits move,
is refused (open question 4). The working tree, the index and HEAD are never
read, so a session cannot lower its gate by editing `.garita/config.yaml` before it asks, nor by
committing the edit. That file is built-in protected (RFC-3 §3), so the edit itself is refused or
asked. With no merge base, the tip's policy judges alone: no diff is needed, and the tip is not
the session's. With no base ref that resolves, or a policy that is unreadable, every path is
`refuse`.

**The output,** one JSON object, as every garita command prints (RFC-1 §5):

```json
{
  "schema_version": 1,
  "status": "pass",
  "policy": {
    "base": "origin/main", "tip": "<commit>", "merge_base": "<commit>",
    "paths": [
      { "path": ".claude/settings.json", "class": "guarded", "source": "matched",
        "needs_person": true, "mode": "refuse",
        "matched_by": [ { "pattern": ".claude/**", "class": "guarded", "folded": false } ] },
      { "path": "docs/guide.md", "class": "routine", "source": "matched",
        "needs_person": false, "mode": "allow",
        "matched_by": [ { "pattern": "docs/**", "class": "routine", "folded": false } ] }
    ]
  }
}
```

- `class`, `source`, `needs_person` and `matched_by` mean what they mean in RFC-3 §6, for one
  path. `source` is `base-unreadable` when the class is, with `class` `null`. `folded` is `true`
  when only the folded match (§3) set the class.
- **`mode`** is what the harness does before the write:

| The path | `mode` |
|---|---|
| `needs_person` is `false` | `allow` |
| `needs_person` is `true`, and the class's `session` is `ask` | `ask` |
| `needs_person` is `true`, and `session` is `refuse` or omitted | `refuse` |
| unreadable class, a `--base` that is missing, local or does not resolve, `..` or an absolute path, or under `.git/` | `refuse` |

  The stricter of the two policies decides `session`: `refuse` wins. `enforce: false` does not
  change `mode`, as it does not change `garita/needs-person` (RFC-11 draft, §6).
- **Anything else is `refuse`.** A `status` other than `pass`, a path missing from `paths`, a
  `mode` the harness does not know, or no answer within its ceiling, is `refuse` for every path
  asked. The harness's `on_unjudged: deny` already does this; the record states it so that a second
  client does the same.
- **`.git/` is always `refuse`.** git tracks nothing there, so no policy can name it, and a hook
  written there runs code.

**Latency.** The query reads two configuration blobs with one `git cat-file --batch` and one
`git merge-base`, and matches in memory. The budget is 100 ms for up to 100 paths on a local
repository, measured in a benchmark. garita stops at 10 s and answers `not-run`, well inside the
harness's 120 s ceiling.

**The contract.** The query's shape is garita's extended contract (RFC-1 §5) until a second tool
answers the same question. Then it is proposed to agent-cli-kit as a profile: a per-path answer
with `path`, `mode` (`allow`, `ask`, `refuse`), `needs_person` and an opaque `matched_by`, and the
rule that anything unknown is `refuse`. The kit owns that profile; garita implements it.

### 2. `ask` gates the session only

- **What the harness binds.** A person's chat answer is bound to the repo-relative path and the
  sha256 of the full proposed content, optionally with its git blob id. There is no tree id in a
  session. A different content, path or answer from `garita policy` needs a new answer.
- **What it never does.** It never counts as a forge approval and never fills a review seat
  (decision 643, RFC-11 draft §8). garita neither reads nor records it.
- **CI is unchanged.** The change still needs `needs_person` met through the forge: code-owner
  review and `garita/needs-person` (RFC-11 draft, §3 and §6).

Signed attestation of a chat answer is on hold, and this record proposes none.

### 3. Case folding and NFC

garita's matcher compares a path and a pattern after NFC normalisation and Unicode full case
folding of both, in CI and in session, for `match`, `protected` and the built-ins alike.

- **The class is the higher of two matches.** A path is matched exactly, as today, and folded; its
  class is the higher. Folding alone can lower a class: a path that matched nothing took `default`,
  which may be the highest class, and its folded spelling may match a `routine` rule; a negated
  class such as `[!a]` matches fewer folded paths. Taking the higher makes the change strictly
  stricter.
- **Escapes and classes fold too.** An escaped literal folds like any other. A character class
  accepts a character when it accepts any character with the same fold.
- **Why everywhere.** git on Linux can hold both `.claude/x` and `.Claude/x`; a checkout on a
  case-folding filesystem writes both to one file. Folding only in session would let CI pass a path
  the session would refuse.
- **The built-ins stay as written.** `**/*.[tT][lL][aA]` folds to the same matches as `**/*.tla`;
  the patterns are left alone.

### 4. Links

- **The harness resolves links before it asks.** For a write through a symbolic link, at the path
  or in any parent directory, it queries both the path as written and the real repo-relative
  target, and the stricter answer holds. A target outside the repository is `refuse`.
- **Hard links.** A file with a link count above 1 is queried under every repo-relative path the
  harness finds for it; when it cannot list them, the write is `refuse`.
- **CI judges each path alone.** git stores no hard links, and stores a symbolic link as a blob
  holding its target, so in CI each path a change touches is judged by itself.

### 5. Migration

| Step | What | Done when |
|---|---|---|
| 0 | Each repository's garita policy names every path urzua's `authority.paths` gates, in `risk.protected` or a `match` rule to a class with `approvals` of 1 or more. A component prefix `p` becomes `p` and `p/**`. The forge's CODEOWNERS covers them (RFC-11 draft, §3) | Every gated path is in the repository's policy. garita's built-ins cover only `.garita/**`, `.github/workflows/**` and the spec files, so without this step garita is no superset |
| 1 | The harness runs a garita client beside urzua's gate. Both answer; the stricter wins | Every repository's sessions query both |
| 2 | A parity fixture per repository: for every path urzua gates, with a child path, a case variant and an NFD spelling, `garita policy` gives `needs_person: true` and a `mode` at least as strict, ordered `allow` < `ask` < `refuse` | The fixture passes in each repository's CI, and §3 is built |
| 3 | `garita risk`, with `garita/needs-person` (RFC-11 draft), is the forge's required check for paths | `garita doctor` is clean on the rules RFC-11 lists |
| 4 | The maintainer removes `paths:` from urzua's configuration; urzua's own ADR is amended on urzua's side | One source remains |
| 5 | `ask` mode: classes may set `session: ask` | The maintainer enables it per class |

Step 2 needs §3: urzua matches case-insensitively, so parity on a case variant fails until garita
folds too.

## Phases

- **Phase 1:** `garita policy` with `refuse` and `allow` only; §3 in the matcher, with RFC-10's
  harnesses updated; migration steps 0 to 2.
- **Phase 2:** steps 3 and 4.
- **Phase 3:** step 5, `session: ask`.

## Open questions

Each has a default that fails closed, which holds until it is answered.

1. **`ask` on built-in protected paths.** Whether a class's `session: ask` reaches `.garita/**`
   and the CI workflows. Default: those paths are always `refuse` in session.
2. **A symbolic link's target in CI.** Whether a change that adds or retargets a symbolic link
   takes the class of its target as well as its own path, and the highest class when the target
   leaves the repository. Default: it does.
3. **Full or simple case folding.** Full folding (`ß` to `ss`) matches more than simple folding and
   no filesystem folds the same way. Default: full, which matches more.
4. **Refs a session can move.** Even a remote-tracking ref lives in the session's own clone, and
   a session with a shell can move it; Bash writes are reported after the fact, not judged before.
   Whether the harness should read the target tip from the forge instead. Default: a remote-tracking
   `--base` only (§1); the session gate is an early refusal, and CI is the gate that binds.
5. **No merge base.** Whether the tip alone judges (§1), or every path is `refuse` as RFC-3 §3
   treats a change with no merge base. Default: the tip alone, since no diff is read and the tip is
   not the session's; reverts to `refuse` if the maintainer prefers RFC-3's rule.

## Non-goals

- Counting approvals or reading a chat answer in CI.
- Judging Bash writes before they land; the harness reports them after.
- Deciding who answers `ask`; the harness and the forge do.

## References

- RFC-1 §2 (base candidates), §5 (output, extended contract) and §7 (surfaces).
- RFC-3 §3 (policy, matching, protected paths) and §6 (`risk`, `garita risk`), with the amendment
  in PR #92 (https://github.com/urzuahq/garita/pull/92): the policy at the merge base and the tip.
- RFC-9 §2: the built-in protected set.
- RFC-10 §2 and §3: the matcher's inputs and the reference function.
- The draft RFC-11 in PR #89 (https://github.com/urzuahq/garita/pull/89): approvals belong to the
  forge, `garita/needs-person`, and chat approvals (§8).
- `rust/crates/garita-core/src/glob.rs` and `rust/crates/garita-core/src/risk.rs`.
