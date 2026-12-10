---
Stable-Id: 01M9B0BA4Y46XMF2JY2QRTZB2F
Status: Accepted
Date: 2026-12-08
Accepted: 2026-12-10
Author: beauwilliams
Deciders: beauwilliams
---
# 14 — From install to a first green gate

> **Amended 2026-12-09,** in answer to "garita RFC-14: simplify baseline growth to escalate the
> class?": "a" (decision 1976). Growing the baseline escalates the change's class and reaches the
> forge through `garita/needs-person`. The second poster and its App, the ruleset with no bypass
> actors, `prune_id`, the shared-poster checks and `baseline/adoption-mixed` are gone, and the
> quickstart needs no forge setup; see Decided so far. This record stays a Draft.

## Summary

The maintainer chose to focus the next release on one path: a new repository, from installing
garita to a first green gate (decision 1613). garita has no outside adopter yet, and that path does
not exist. Nothing writes a configuration, a repository with existing findings is red from its
first run, and no document walks through it. This RFC proposes:

1. **`garita init`,** which reads the repository's files, writes a starter `.garita/config.yaml`
   for the user to review, and reports what it detected as JSON. It never overwrites a config, and
   `--dry-run` writes nothing.
2. **A finding baseline,** `.garita/baseline.json`, committed and protected by the built-in
   `.garita/**` pattern. Findings it lists are admitted, and only new findings block. An entry
   matches a finding on its exact check, rule, file and message, up to a count and a severity. The
   baseline is read from the merge base, the target branch's tip and the head. A change that only
   shrinks it needs no person. A change that grows it, one whose head count or severity for some
   entry exceeds the merge base's, escalates the change's class, as RFC-7 escalates a weakened
   test. On the forge that need goes through the existing `garita/needs-person`, where approvals
   from `baseline.approvers` meet it. ci reads no approval: it admits a grown entry only up to the
   change's own delta.
3. **A quickstart,** `docs/reference/quickstart.md`: install, init, doctor, hooks, the first run,
   a baseline when needed, and a ci job. It reaches a green gate with no forge setup. Hardening the
   forge comes later, and `doctor` reports it as a warning (RFC-11 §3). §3 sketches the quickstart,
   and it is written once this RFC is accepted.

## Amends

- **RFC-1 §7, surfaces.** garita gains `init`, `baseline write` and `baseline prune` (§1, §2).
  `doctor`'s `next_action` is `garita init` when no config exists.
- **RFC-1 §5, `describe`.** It declares the three commands with profile `run` and `safe: false`.
  `safe` is per command (agent-cli-kit RFC-1), so `init --dry-run` cannot be declared safe on its
  own. That is agent-cli-kit's to settle, and an issue will be filed there.
- **RFC-1, open question 4,** "Only new findings": answered by §2, with a committed baseline and
  not a comparison against a run at the base.
- **RFC-3 §3, protected paths.** "`protected` adds paths to that set; nothing removes one" gains one
  exception: a change to the exact byte path `.garita/baseline.json` that only shrinks it, deleting
  it included, adds no class and needs no person (§2.5, decision 1704). The exception applies in
  both of RFC-3's matching passes, exact and folded (decision 1058), and only to that byte path.
  Every other spelling that folds to it, such as `.garita/Baseline.json`, stays protected.
- **RFC-3 §3 and §6, with RFC-7.** For the exact byte path `.garita/baseline.json`, a judgement of
  its content replaces the path match, as RFC-7's pass reads a test diff. The path adds no class
  through `match` or the protected set. A shrink adds none (decision 1704), and any other change
  at the path adds the highest class as an escalation (§2.5). The `risk` key shows it with a
  `matched_by` entry whose `rule` names the finding that set it, and `source` is `escalated` when
  the change's other paths alone rank lower. The escalation is built in, not a `risk.escalate`
  entry, so no policy can drop it.
- **RFC-9, open question 2,** "whether `garita init` should write the template": yes, as §1.3 says.

This RFC also proposes the amendments below. Decisions 1704 and 1976 did not cover their detail;
they are accepted with this RFC or not at all.

- **RFC-11 §3, coverage.** The highest class's patterns still include the built-in protected set,
  but CODEOWNERS coverage leaves out `.garita/baseline.json`, since the forge sees only that the
  file changed and would ask a code owner for every prune, which decision 1704 rules out.
  - **CODEOWNERS.** `doctor` accepts exactly one form: the last line that matches the path is the
    anchored line `/.garita/baseline.json` with no owners, placed after every owned line that
    matches it. Owned lines that match it include `*`, `.garita/`, `/.garita/`, `.garita/**`,
    `/.garita/**` and `/.garita/*`. That line is not a `doctor/codeowners-gap`; any other line that
    takes ownership away from a `.garita/**` path still is. A line that gives the path owners is
    `doctor/codeowners-baseline-owned`, with §3's severity rule.
  - **The line also covers a directory.** It takes ownership from every path under
    `.garita/baseline.json/`, should that path become a directory. garita classes such a change as
    protected and not a shrink, and RFC-11 §6's need for it is one no approval meets (§2.5), so it
    merges only through RFC-11 §6's bypass.
  - **`required_reviewers` keep covering the file.** Their `file_patterns` have no negation, and
    whether they match `[ ]` ranges is RFC-11's open question 2, so the carve-out cannot be written
    for them yet. Where a rule's `file_patterns` match the path, `doctor` reports
    `doctor/baseline-carve-out-unsupported` at `warning`, and a prune waits for those reviewers.
    That is stricter than decision 1704 and never weaker.
- **RFC-11 §3, what it requires.** The table gains two rows, with §3's severity rule:
  - an active ruleset or branch protection requiring `garita/ci`, the check the quickstart's ci job
    posts (§3). Missing, it is `doctor/ci-not-required`. ci is what holds a change to the
    baseline's counts and fails a stale entry.
  - `baseline.approvers` at the tip holding at least as many eligible members as the highest
    class's `approvals`, and at least one: members of the listed teams who are not bots or the
    agents' App, as RFC-11 §1 counts them. Fewer is `doctor/baseline-approvers-short` at
    `warning`, since growth then cannot be approved. A membership read that fails is
    `doctor/rulesets-unreadable` at `error`, naming the membership read, as RFC-11 §3 reports
    every failed forge read.
- **RFC-11 §3, severity before hardening.** Decision 1976 makes forge hardening a `doctor` warning
  that a repository acts on after its first green gate. Under `enforce: false`, which `init`
  writes, RFC-11 §3 already gives its rows `warning`, `doctor/status-unpinned` included (decision
  1975). It keeps `doctor/rulesets-unreadable` at `error` whatever `enforce` says, so a token that
  cannot read the forge stays an `error` before hardening too. Whether that should change for a
  repository that has not hardened its forge yet is RFC-11's to design, not this RFC's.
- **RFC-11 §6, the needs `garita/needs-person` covers.** CODEOWNERS leaves `.garita/baseline.json`
  out, so `garita/needs-person`'s existing poster judges a change to it that is not a shrink
  (§2.5). There is no second check run, App or ruleset. Two of §6's bullets change:
  - **The content-based bullet gains growth.** The poster treats a `baseline/grown` escalation as
    a content-based need (§1, decision 784), not as one of the RFC-7 escalations that §6 says no
    approval meets. Its group is the teams in `baseline.approvers` at the target tip (decision
    1831). It is met by approvals at the head from as many distinct members as the larger of the
    highest class's `approvals` at the merge base and at the tip, a side with no `risk` section
    counting 1, and at least one, each with §1's exclusions. For this need, that answers RFC-11
    open question 1's "how many members of group X".
  - **The no-static-path bullet gains every other non-shrink at the path,** which no approval
    meets: a baseline that is `baseline/unreadable` at the head or the merge base, which includes
    a tree, a symbolic link, a gitlink or mode `100755` at the path and more than one merge base,
    and a change to `version`, with or without a grown tuple (`baseline/changed`). Only §6's
    bypass clears it.
  - **How the poster judges it.** It reads the baseline's blobs at the merge base, the tip and the
    head through RFC-12 §1's isolated, hash-checked reads, pairs renames by §2.4's exact-content
    rule, sums the head's entries that map to one tuple as ci does, and runs no head code.
- **RFC-12 §1, Bash writes and row 4.** The exact byte path `.garita/baseline.json` gains a row
  before row 4: when the path is absent, or is a regular, non-executable file with one link, its
  `mode` is `allow`, with `reason` `baseline`. A query before a write tool creates the file
  therefore answers `allow`, and a Bash write that deletes it, or leaves it in that state, does not
  stop the session. Rows 1 to 3 still apply first. Every other spelling, a symbolic link, a
  directory, a path under it, or a file left executable is judged as before. §2.5, "In session",
  gives the reason.

## Decided so far

Decided by the maintainer on 2026-12-08 (decision 1704). The question was: "Draft RFC-14 (PR #131)
adds a committed finding baseline (.garita/baseline.json, protected). Q1: may a change that only
shrinks the baseline skip the protected-path rule? This amends RFC-3's 'nothing removes one'. Q2:
is a stale baseline entry an error at ci/merge and a warning at commit/push?" The answer was "a:
yes to both".

1. A change that only shrinks the baseline needs no person. That is the RFC-3 §3 amendment above:
   an exception to the protected-path rule. A shrink adds no class, so it never escalates.
2. A stale entry is an `error` at ci and merge, and a `warning` at commit and push (§2.6).

The decision covered no more than these two. How the forge and the session honour the first, the
RFC-11 §3 coverage carve-out and the RFC-12 §1 row, are this RFC's proposals and are accepted with
it.

Decided by the maintainer on 2026-12-08 (decision 1831). The question was: "garita RFC-14: who may
approve baseline growth?" The answer was "a) A separate baseline.approvers setting in
.garita/config.yaml, teams only, org admins not accepted, starting empty (no growth until filled)".

3. Who may approve baseline growth is a separate `baseline.approvers` setting in
   `.garita/config.yaml`: a list of teams only. An `OrganizationAdmin` is not accepted in it. It
   starts empty, so no growth can be approved until a person fills it (§1.3, §2.5). Under decision
   1976 it is the group of growth's content-based need in `garita/needs-person` (RFC-11 §1).

Decided by the maintainer on 2026-12-09 (decision 1976). The question was: "garita RFC-14:
simplify baseline growth to escalate the class?" The answer was "a) Growth escalates the change's
class, as RFC-7 does for a weakened test, through the existing garita/needs-person. Drop the second
poster and App, the no-bypass ruleset, prune_id, shared-poster checks and adoption-mixed. The
quickstart reaches green with no forge setup; forge hardening is a later doctor warning."

4. Growing the baseline escalates the change's class (§2.5), and the need reaches the forge through
   `garita/needs-person` (RFC-11 §6), as a content-based need that approvals from
   `baseline.approvers` meet (decision 1831). There is no `garita/baseline-growth` check run.
5. The second poster and its App, the ruleset with no bypass actors, `prune_id`, the shared-poster
   checks (`doctor/baseline-growth-shared-poster`) and `baseline/adoption-mixed` are gone.
6. The quickstart reaches a green gate with no forge setup (§3). Forge hardening is a `doctor`
   warning for later (RFC-11 §3).

Removed with them, as this RFC's own judgement:

- **Because each served only the second poster:** `doctor/baseline-growth-not-required`,
  `doctor/baseline-growth-queued`, and the poster's output format and retarget trigger.
- **Under decisions 1976 and 1974:** the rule that kept the gate's inputs at `error` under
  `enforce: false`, and the poster's failure for an entry whose file is absent. Both defended
  against a hostile head. Decision 1974 takes agents as cooperative but fallible, with the forge's
  required review on protected paths as the one boundary, and decision 1976 makes that review
  later hardening. An absent file's entry is still stale at ci (§2.6).
- **`baseline/moved`,** folded into `baseline/stale`: both had the same severities and the same
  fix, so an entry whose file is absent at the head is stale, renamed or not, and decision 1704
  covers it (§2.6).

## Motivation

**The first run decides adoption.** An agent asked to adopt garita installs it and then has to
write a config by hand from RFC-1 §3 and the template. It must know which adapters exist, which
parser each tool needs, and which triggers to use. Once configured, a repository with forty lint
errors and a dozen type errors gets `fail` on every commit. Then the agent's choices are all bad:
fix everything first, turn the checks off, or set `min_severity` so high that new errors pass too.

**Neither problem is new.** RFC-9 left `garita init` open (its question 2), and RFC-1 left "only new
findings" open (its question 4). Both block the same path, and both are small once the other parts
exist. Every adapter finding already carries a rule, a file and a message, and none of them holds
the line, so a finding keeps them through edits elsewhere in the file. `doctor` already says whether
the gate will run, and `hooks install` already writes hooks safely.

**garita's users are agents.** Every step on the path must give a JSON report with a `next_action`
that leads to the next step. Prose that only a person can follow is no use to them.

## Proposal

### 1. `garita init`

#### 1.1 What it detects

`init` reads files and runs nothing: no tool, no package manager and no hook. Its answer depends
only on the tree, git config and the running version, so two runs of one version on the same
commit and config write the same file.

| Evidence | Check it writes |
|---|---|
| `.oxlintrc.json` or `oxlint` in a `package.json` script | `lint`: `<pm> exec oxlint {files}`, parser `oxlint` |
| `.oxfmtrc.json` or `oxfmt` in a script | `format`: `<pm> exec oxfmt --check {files}`, parser `oxfmt` |
| `tsconfig.json` at the root, or `tsc` in a script | `types`: `<pm> exec tsc --noEmit --pretty false`, parser `tsc` |
| An ESLint config file | `lint`: the script that runs it, parser `exit-code` |
| `package.json` scripts named `lint`, `typecheck`/`type-check`, `test`, `format`/`format:check` | `<pm> run <script>`, parser `exit-code`, unless a row above already covers it |
| `turbo.json` with a task of the same name | The same check with `via: turbo` and `{affected}` |
| `Cargo.toml` | `cargo check`, `cargo clippy -- -D warnings` and `cargo test`, parser `exit-code` until the cargo adapter exists |
| `.urzua/config.yaml` | `records`: `native: urzua` |
| Always | `clean-tree`: `builtin: clean-tree` at push and ci |

- **`<pm>` is the lockfile's package manager:** `pnpm exec oxlint {files}` under
  `pnpm-lock.yaml`, and likewise for npm, yarn and bun. With no lockfile, or more than one, the
  JavaScript rows are reported under `detected` and not written.
- **Both linters present** write two checks, `lint-oxlint` and `lint-eslint`, so neither hides the
  other. With one, it is `lint`.
- **The narrowest trigger that fits each kind.** Lint and format run at commit, push and ci. Types
  run at push and ci. Tests and builds run at ci only, so a first commit never waits on a test
  suite. `merge` is left out, since RFC-1's merge gate is opt-in.
- **No budgets.** `init` has no measurements to set them from, and a person adds them later. A
  command that proposes budgets from past runs is future work, outside this RFC.
- **`requires`** is the running garita's version, so an older binary refuses the config instead of
  misreading it.
- **What it cannot map, it reports and does not guess.** An existing hook manager's config, a
  `core.hooksPath`, or a hand-written `.git/hooks/pre-commit` is listed under `detected` with the
  commands it calls, as an `init/existing-hooks` finding at `warning`. `init` neither migrates it
  nor deletes it. `hooks install` still refuses to overwrite it without `--replace` (RFC-1 §7).

#### 1.2 What it writes

Two new files, and nothing else: `.garita/config.yaml` and `.garita/.gitignore`, the latter
holding `receipts/`. If `.garita/config.yaml` exists, `init` writes nothing. It reports `fail`
with an `init/config-exists` finding at `error`, exits 1 and gives `garita doctor` as
`next_action`. There is no `--force`. A person removes the file if they mean to start over. An
existing `.garita/.gitignore` is left as it is and reported at `info`.

**In a gated session `init` ends the session.** Both files match the built-in protected pattern
`.garita/**`, and RFC-12 §1 stops a session when Bash writes such a path. An agent in a session
the harness gates therefore runs `garita init --dry-run`, which writes nothing, and shows the
person its `would_write`. That report's `next_action` is `garita init`, with a message saying it
stops a gated session. The person runs it, or lets the agent run it knowing the session ends; the
next session starts from `garita doctor`.

#### 1.3 The risk section

`init` copies the `risk` section of `docs/reference/config-template.yaml` (RFC-9 §1) whole, its
`match` and `protected` lists included, with `enforce: false`. A pattern for a file the repository
does not have costs nothing. To `protected` it adds each tool configuration it read as evidence for
a check it wrote: `.oxlintrc.json`, `.oxfmtrc.json`, `tsconfig.json` and the ESLint config file.
Editing one can hide a finding from its tool, and a finding that disappears lets `prune` shrink the
baseline with no person. Inline suppression comments, such as `// eslint-disable` or `//
@ts-ignore`, and `package.json` scripts that a check calls can hide findings the same way. They are
out of scope here: protecting `package.json` would put every dependency change in the highest class,
and a check against new suppressions is a check of its own, not proposed here. Classes are matched
and reported from the first run, and they block nothing until a person sets `enforce: true`. That is
RFC-3's "observe before enforcing" applied to adoption.

It also writes the setting that names who may approve baseline growth, `baseline.approvers`, empty.
It is a list of teams only, read from the target tip, and an `OrganizationAdmin` entry is not
accepted in it (decision 1831). An empty setting approves no growth, which fails closed.
`config-template.yaml` gains the same setting, so the template and `init` stay one source.

#### 1.4 Its report

A run report of agent-cli-kit's base contract (RFC-1 §1), like every garita command, with
`status` `pass` when it wrote the config and `next_action` `garita doctor`. Three keys belong to
garita's extended contract (RFC-1 §5) until a second tool needs them:

- `detected`: one entry per piece of evidence, with the file it read, the tool, and the check it
  produced or `null` with the reason;
- `wrote`: each file's path and sha256;
- `would_write`: with `--dry-run`, in place of `wrote`, each file's path and full text.

`--dry-run` writes nothing. It is the form an agent should run first, to show the person the config
before it exists.

#### 1.5 Beside `doctor` and `hooks install`

`init` writes the config, `doctor` says whether this machine can run it, and `hooks install` writes
the hooks. They chain through `next_action`. `init` installs no hooks, because a config no person
has reviewed should not start blocking commits.

### 2. Finding baselines

#### 2.1 How other gates do it, and the choice

There are three common designs:

- **Compare with a run at the base.** Run each check on the base too, and block only on findings
  the head adds. This needs no file, but it doubles each check's cost. It cannot run at commit,
  where there is no base run, and it is only as stable as the tool's output on two trees.
- **A committed baseline file.** Write today's findings to a file in the repository, and admit
  exactly those. Many static analysers ship this, often with a count per entry. It is cheap, works
  at every trigger, and is reviewable in a diff. Its known faults are that it is easy to regenerate
  over new findings, and that entries for fixed findings linger.
- **A ratchet on totals.** Commit a count per check, and fail when it rises. It is the cheapest,
  but one finding fixed can then hide one added, in another file.

**garita takes the committed file** and fixes both faults. Growth escalates the change's class, so
a person sees it (§2.5). Entries for fixed findings fail ci (§2.6), so honest work only shrinks the
file between approved growths.

#### 2.2 Where it lives and what it holds

`.garita/baseline.json`, committed. It is under `.garita/**`, which RFC-3's built-in protected set
already covers, so it needs no new pattern, and no repository with a `risk` section can leave it
unprotected; a config with no `risk` section has no classes at all (RFC-3 §6). It is one
JSON object with two keys: `version`, which is `1`, and `entries`. Each entry holds `check`, `rule`,
`file`, `message`, `severity`, `count` and `fingerprint`, sorted by check, file and fingerprint so a
diff is readable. garita writes one layout: each entry on a line of its own, its keys in that
order, so a diff shows each changed entry as one line. `garita baseline write` creates it from a run
of every check at scope `all`. It refuses to replace an existing file without `--replace`, as
`hooks install` does.

garita reads the baseline only at that exact byte path, and only as a regular-file blob, mode
`100644`. A missing path is an empty baseline: it admits nothing and raises no finding. Each of
these is a `baseline/unreadable` finding at `error`, and the run then admits nothing, which fails
closed:

- a tree, symbolic link or gitlink at the path, or mode `100755`;
- a file that does not parse, or a `version` garita does not know;
- an unknown key, at the top level or in an entry;
- two entries with the same `check`, `rule`, `file` and `message`;
- a `file` that is not canonical: absolute, holding an empty, `.` or `..` segment, starting `./`,
  or holding a `\` or NUL;
- an entry whose `fingerprint` does not recompute from its `rule`, `file` and `message`
  (`rust/crates/garita-core/src/adapter/fingerprint.rs`);
- bytes that differ from garita's own serialization of what they parse, in the layout above.

#### 2.3 How findings are matched

- **On the exact tuple, counted.** A finding is admitted when an entry has the same `check`,
  `rule`, `file` and `message`, its severity is at or below the entry's `severity`, and the entry's
  `count` is not used up. A file with three identical findings and an entry of `2` has one new
  finding. The fingerprint is a 64-bit FNV hash, so two tuples can share one: it is only an index
  for lookup, never a match. Line and column are not in the tuple, so moving code does not make a
  finding new. Changing its message does, and that is intended.
- **What can be baselined:** only findings from a tool adapter or a native tool, never a builtin's
  or garita's own (`no-op`, `crash`, `budget`, `budget-regression`, `risk`, `baseline/*`,
  `<tool>/unrecognized-output`). Those are about the gate, not the code. A check parsed by
  `exit-code` has no finding with a file. Its failure cannot be baselined, and `baseline write`
  reports it with a `baseline/unlistable` finding at `warning`.
- **The residual case.** Fixing one finding and adding another with the same rule and message in
  the same file leaves the count used exactly, so the new one is admitted. No file-level baseline
  can tell the two apart without the line, and the line is what makes a baseline break on every
  edit. garita accepts this.

#### 2.4 Which baseline applies

- **Three sides.** garita reads the baseline at the merge base, at the tip of `--base` and at the
  head, and maps every side's entries to the head's paths by the renames garita pairs (Renames,
  below). Then, for each tuple, with a side that lacks it counted as 0:
  - The tuple is **grown** when its head count or severity exceeds the merge base's.
  - When it is not grown and its `file` is not one the change touched, garita admits the head's
    entry.
  - Otherwise garita admits `min(head, tip + max(0, head − merge base))` findings. The severity is
    the head's when the head raised it over the merge base, and otherwise the lower of the head's
    and the tip's.

  A tuple absent at the head is not admitted. A head that shrinks the file is held to the smaller
  file at once.
- **Files the change touched** are the paths git reports as changed between the merge base and the
  head, both sides of a rename included; at commit with no `--base`, between HEAD and the index.
- **Why the tip counts only in touched files.** The tip's smaller count records a fix on the
  target. In a file the change did not touch, the merged result keeps the target's version of that
  file, fix included. Holding the head to the tip's count there would fail every open pull request
  after each prune until it rebased, and a rebase is a new push, which dismisses its approvals. In
  a file the change touched, the head's version is what merges, so a count the target has pruned
  admits nothing there. A change in one file can raise a finding in another it did not touch, such
  as a type error. That finding is held to the merge base's count, which the stale rule keeps equal
  to the findings the target had (§2.6). The residual is §2.3's fix-one-add-one swap split across
  two changes: the target fixed a finding with the same tuple, and this change adds one. An agent
  can widen it by choosing an older merge base, from before the fix. garita accepts it, the older
  merge base included.
- **What a grown tuple admits.** A reviewer approves the change from the merge base to the head,
  not from the tip. Say a tuple is 3 at the merge base, the target prunes it to 1, and the branch
  takes it to 4 with a "+1". Admitting the head's 4 would admit 3 more findings than the tip
  allows, and the reviewer saw one. The formula admits the tip's 1 plus the reviewed 1. The delta
  is applied on top of whatever the target now holds, so the target's later prunes stay in force.
  Requiring the merge base to be the tip would fail every approved growth whenever the target
  moved.
- **Read before anything runs.** garita resolves the merge base, the tip and the head to commit
  ids and reads the baseline's blob at each before any check runs, in the class judgement (§2.5).
  A check runs head code, so nothing read after the first check is trusted.
- **At ci, local refs are never trusted.** Setup steps such as `pnpm install`'s lifecycle scripts
  run head code before garita starts, and can move `refs/remotes/origin/<target>` to the head, so
  that the merge base, the tip and the head are one commit. At ci `--base` gives the target
  branch's name and nothing more: `origin/<target>` names `<target>`, and no local ref is read.
  A moved ref therefore changes no number. At ci, garita:
  - takes the target tip from `GET /repos/{o}/{r}/branches/{target}`, with the job's token, never
    from a local ref;
  - takes the head from HEAD, which must equal the event's `pull_request.head.sha`. The default
    `pull_request` checkout is the merge ref, whose HEAD is a merge commit, so the job must check
    out `pull_request.head.sha` (§3). On a `merge_group` event the head is `merge_group.head_sha`
    and the tip is `merge_group.base_sha`, the queue base, not the branch's current tip;
  - fetches that exact tip commit id from the remote, whatever a local ref says. The hash check
    below makes the fetch safe: an object that is not the one named fails it. No local ref is
    compared with the tip, so a target that moves between checkout and the API read is not an
    error;
  - computes the merge base of those two commits and reads every commit, tree and blob it needs
    through RFC-12 §1's isolated reads, checking each object's hash. An object still missing after
    the fetch is unreadable;
  - reads the event from the file `GITHUB_EVENT_PATH` names, of the kind `GITHUB_EVENT_NAME`
    names, and calls the API at `GITHUB_API_URL` for `GITHUB_REPOSITORY` with `GITHUB_TOKEN`, as
    GitHub Actions sets them. A run outside Actions sets the same variables, as the quickstart's
    test does (§3). With no event file, a head that holds a baseline is `baseline/unreadable`.

  A failed API read or fetch, a HEAD that is not the head SHA, more than one merge base, or any
  object that fails its hash is `baseline/unreadable`, and the run admits nothing. This keeps an
  honest job's numbers equal to what `garita/needs-person`'s poster judges.
- **The threat model.** The boundary is the forge: `garita/needs-person`, whose poster judges the
  class from git and runs no head code (RFC-11 §6), and the forge's rules that require it. Growth
  escalates there whatever ci does. ci is not a boundary against a hostile head, which controls the
  runner once it runs. What ci holds, its counts and stale entries, keeps honest work exact. A
  head that subverts ci can merge a baseline the poster accepts, which never grows a count past
  what a person approved. Findings it hid from its own run are not in that baseline, so they
  surface as unbaselined on the next run. It can also keep an entry whose file it deleted, so a
  later file at that path is admitted up to that count; a person once approved that count, which
  is §2.5's spare-count residual. Until the forge is hardened, nothing on the forge requires the
  person at all (§3): garita reports the escalated class on every run, and `doctor` warns.
- **The base without `--base`.** `push` uses RFC-1 §2's base candidates, as scope `changed` does.
  At `push`, `ci` and `merge`, no merge base, more than one, or a shallow clone that cannot reach
  it, is a `baseline/unreadable` finding. With more than one, which side a reviewer saw is not
  defined. At commit with no `--base`, garita reads HEAD's committed file as the merge base and the
  tip, and the staged one as the head. A staged change cannot alter HEAD's, and push and ci judge
  it again.
- **Renames.** Every side's entries are moved to the head's paths before the counts are compared.
  The merge base's and the head's entries move by the renames garita pairs between the merge base
  and the head, and the tip's by those between the tip and the head; at commit with no `--base`,
  where the merge base and the tip are HEAD, all three move by those between HEAD and the index.
  An entry for the old path and one for the new path can then map to one tuple:
  - **To judge growth,** garita sums the head's entries that map to one tuple, and takes the
    highest of their severities. A head that keeps `a.ts: 5` after renaming `a.ts` to `b.ts` and
    adds `b.ts: 5` has 10 for that tuple, which is grown over the merge base's 5 and escalates. On
    the merge base and the tip, the larger of the two counts and the higher of the two severities
    are taken.
  - **To admit,** ci takes the larger of the head's two counts, so a rename never admits more than
    one entry's count.
- **A renamed entry is the renaming change's to rewrite.** An entry whose `file` is absent at the
  head is stale (§2.6), whether or not garita pairs it as renamed, and `garita baseline prune`
  rewrites a paired entry's path. The change that renames a file therefore rewrites its entry
  itself, and no later change inherits the old path.
- **How garita pairs renames.** garita does not use git's rename detection, whose similarity
  scoring and limits can differ between the git a ci runner has and the git the poster has. It
  pairs a path deleted on one side with a path added on the other only when both are regular-file
  blobs with the same blob id, and no other deleted or added path in the diff has that blob id. It
  is a function of the two trees alone. `prune` pairs between the work tree and the merge base it
  finds as `push` does, from `--base` or RFC-1 §2's base candidates, so ci, the poster and `prune`
  pair the same paths for a committed head. A rename with edits, or one whose content another path
  shares, is not paired: its entries do not move, so the head's entry at the new path is a grown
  tuple and escalates. That admits less, never more.
- **`garita judge`** applies the baseline to the session checks it runs (RFC-13). It reads the file
  at the merge base and at the tip, never from the work tree, as it reads the policy, so the
  session cannot admit its own findings.

#### 2.5 It shrinks freely, and growth escalates the class

- **Shrink.** `garita baseline prune` removes entries no current finding uses, lowers counts to
  the matches, and rewrites the paths of paired renames. It never adds a tuple, raises a count or
  raises a severity, so an agent may run it. It is the `next_action` of a stale entry. It writes
  its temporary file at the work tree's root, outside every protected pattern, and renames it over
  the baseline. When a rewritten path makes two entries one tuple, `prune` takes the larger of
  their counts and the higher of their severities, then lowers both to the matches, so merging
  never raises either. A change to `.garita/baseline.json` that only shrinks it needs no person
  (decision 1704). For that file it is not a touched protected path and adds no class, and the
  rest of the change is classed as usual.
- **What only shrinks means.** The exception covers the exact byte path `.garita/baseline.json`,
  in both matching passes, exact and folded (RFC-3 §3, decision 1058). A path whose bytes differ,
  even one that folds to it, stays protected in both passes. Rename pairing (§2.4) does not join
  paths for this: a rename into or out of the path is a deletion of one path and an addition at
  the other, each judged on its own. At that path, the change only shrinks when all of these hold:
  - at the head, the path is absent or a regular-file blob of mode `100644`. A tree, a symbolic
    link, a gitlink or mode `100755` is not a shrink, whatever the content: a symbolic link's
    target text could itself be valid JSON, so this is decided from the tree entry's type and
    mode, never from a parse failure;
  - at the merge base, the path is absent or such a blob;
  - both sides read without a `baseline/unreadable` finding (§2.2) and have the same `version`. A
    side where the path is absent has no version and matches any;
  - no tuple is grown (§2.4).

  A path-only rewrite of a paired rename is therefore a shrink, and so is deleting the file, which
  leaves an empty baseline. Anything else is not a shrink, and the path keeps the highest class.
  `prune` keeps the file's `version`, so its output always meets the version condition.
- **Growth escalates the class.** garita judges the baseline inside the class judgement, as RFC-7
  §2's escalation pass judges a test diff: after the policy is read and before any check runs, so
  nothing in the head's configuration can skip it. For the exact byte path, this judgement
  replaces the path match: the path adds no class through `match` or the protected set, a shrink
  adds none, and any other change at the path adds the highest class as an escalation. That is
  the class the path has without decision 1704's exception, so growth asks for what any other
  change to `.garita/**` asks. Each grown tuple is a `baseline/grown` run finding at `info`, which
  changes the class and not the run's status, as RFC-7 §4's findings do. A change that is not a
  shrink because it changes `version`, and reads without `baseline/unreadable`, is one
  `baseline/changed` finding at `info`, with the same effect, whether or not it also grows a
  tuple. The `risk` key
  shows the escalation in `matched_by`, with `rule` the finding's id, `path`
  `.garita/baseline.json`, `pattern` the same id and the class. `source` is `escalated` when the
  change's other paths alone rank lower. When the policy cannot be read,
  or there is no merge base, the class is unreadable and needs a person, as RFC-3 §3 says.
  `garita baseline write --replace` can grow the file, and its report counts the tuples `added`
  and `removed`. Growth is measured against the merge base because that is the diff a reviewer
  sees.
- **By trigger.** At every trigger a grown tuple is admitted up to its delta (§2.4), and the class
  escalates. garita never reads the approval itself, at any trigger. Under `enforce: false` the
  class blocks nothing in garita's run; `garita/needs-person` still fails on it, as RFC-11 §6 says
  for every need. The receipt records the grown tuples (§2.6).
- **On the forge.** CODEOWNERS leaves the file out (RFC-11 §3, as amended), since the forge sees
  only a changed path and would ask a code owner for every prune. A change to the file that is not
  a shrink is therefore judged by `garita/needs-person` (RFC-11 §6, as amended). Growth is a
  content-based need, met by approvals from `baseline.approvers`. Any other non-shrink
  (`baseline/unreadable`, which includes a tree, a symbolic link, a gitlink or mode `100755`, or
  `baseline/changed`) is a need with no static path, met by no approval, only by §6's bypass.
  When an approval takes effect, and how a bypass clears the status, are RFC-11 §6's, as for
  every other need.
- **Who may approve.** Decision 1831: `baseline.approvers`, a list of teams only. An
  `OrganizationAdmin` is not accepted in it, and `init` writes it empty. The poster reads the
  setting from the target tip only, never the head or the merge base. The head would let a change
  pick its own approvers. The merge base is an older state of the target that the tip has
  replaced: a team removed since should no longer approve, and taking the stricter of the two
  would let that old state veto a team the target has since added. The tip cannot be changed
  without a change to `.garita/config.yaml`, which is protected and needs a person once the forge
  requires code-owner review on it (§3, step 8). A tip with no approvers set leaves the need unmet.
- **How many.** Growth needs as many distinct approvers from the setting as the larger of the
  highest class's `approvals` at the merge base and at the tip, and at least one, each counted
  with RFC-11 §1's exclusions. A side with no `risk` section counts 1. A class with
  `approvals: 2` therefore needs two members for a growth, as it would for any other change to
  `.garita/**`. The count takes the stricter of the two sides, as RFC-3 §3 does for `approvals`,
  since a larger count only asks for more. The approvers come from the tip only (above), since
  taking the stricter of two team lists would let an older state veto a newer team.
- **Concurrent prunes.** Two changes that make the same edit to one entry merge cleanly in git.
  When two changes each fix one of an entry's two findings and each lowers it from 2 to 1, the
  target holds a spare count, since nothing runs ci on a push to the target. The next change's ci
  reports it stale (§2.6), and `prune` removes it with no person. Until then it admits at most one
  finding with the same tuple, which a person once approved: §2.3's fix-one-add-one swap across
  changes. garita accepts it.
- **Concurrent growths.** Two approved growths that make the same edit to one entry, such as 2 to
  3 for two new findings, merge cleanly and lose one delta. The target then holds one finding more
  than its entry admits, and the next change's ci fails on a finding that change did not add.
  `prune` cannot clear it, since it never raises a count: it needs a fix or another approved
  growth. A required status check with `strict_required_status_checks_policy` on moves that cost
  to the second growth: it must rebase onto the first, and then fails its own ci until it raises
  the entry again.
- **In session.** RFC-12 §1 stops a session when Bash writes a built-in protected path, so
  `garita baseline prune`, run by an agent, would end the session that ran it. This RFC amends
  RFC-12 §1 for the exact path, absent or a regular file, rather than routing prune through a
  judged write. The policy query takes paths, not content, so a judged write could not tell a prune
  from a growth either; it would need a content-judging query that RFC-12 does not have. Nor does
  the session gate need to: `garita judge` reads the baseline from the merge base and the tip,
  never the work tree (§2.4), so a session that grows the file admits nothing in session, and the
  growth escalates the class wherever the change is judged. A symbolic link, a directory or an
  executable file at the path, and every other spelling, still stop the session.
- **Why ci reads no approval.** An earlier draft had ci read an approval check run before
  admitting growth. Four reviews found five ways around it: setup steps that move local refs
  before garita reads them, a check run posted for the head SHA under GitHub Actions' App by a
  workflow on another branch, a bypass of `garita/needs-person` for an unrelated need, a
  latest-run filter that hides a later run, and a head commit the job never pinned. They share one
  cause: a ci job runs head code, so nothing it reads is stronger than the job. RFC-11 already
  moved every approval to the forge and posts needs from a job that runs no head code. Growth
  follows it, and ci only bounds what a growth admits by the reviewed delta.
- **Why not refuse growth at ci outright.** That was weighed: ci would admit no grown tuple, and
  growth would land only as a protected change under RFC-11's flow. It does not keep adoption
  working. The ci job is required, and an entry landed ahead of its finding is stale at ci, an
  `error` (decision 1704), so after adoption growth could never land. A tool upgrade that rewrites
  its messages (open question 1) would then have no way through but fixing every finding at once.
- **Why not a check run of its own.** An earlier draft posted growth as `garita/baseline-growth`,
  from a second poster under its own App, required by a ruleset with no bypass actors. It needed
  one App per target branch, `doctor` rows to check the App and ruleset, and forge setup before
  the first green gate. Decision 1976 replaced it: growth is one more reason a change needs a
  person, and garita already has one path for those. What that gives up: a bypass of
  `garita/needs-person` by any actor in `risk.people`, `OrganizationAdmin` included when it is
  listed, clears growth too. That widens decision 1831's set, which excludes `OrganizationAdmin`,
  and decision 1976 accepts it. RFC-11's `doctor/merged-with-bypass` reports a bypass of the
  needs-person ruleset afterwards when the actor is outside `risk.people`. A bypass by an actor in
  `risk.people` is §6's clearance, which that finding does not report, so such a growth is seen
  in the merge's diff and in the receipt's `grown` total (§2.6). So is an admin's bypass under
  classic branch protection with `enforce_admins` off, which RFC-11 open question 6 leaves
  unreported.
- **Adoption.** A change that adds `.garita/config.yaml` to a target that has none adopts garita.
  Neither the merge base nor the tip has a `risk` section, so there is no policy to escalate under
  (RFC-3 §3), and the target has no gate for the change to weaken. ci runs the head's config,
  since the tip has none, and that config defines the checks for staleness (§2.6). The head's
  baseline applies to its own change: every tuple is grown, and each is admitted up to its delta,
  its whole count. The adopting change may touch other paths, and its baseline may list findings
  it adds itself; a person reviews it as they would any change to a repository with no gate. After
  adoption, a change that adds or raises an entry is growth and escalates. Branches cut before
  adoption have a merge base with no policy and no baseline: their class is unreadable (RFC-3 §3)
  and their findings unadmitted, so they rebase onto the target first.
- **Merge queues.** A queue's `merge_group` commit is one no reviewer saw. garita judges its class
  against the queue base like any other commit, so a grown tuple escalates there too, and the
  approval on the pull request is not at that commit. How `garita/needs-person` is posted on a
  queue commit is RFC-11 §6's. Binding the queue commit's baseline to the reviewed delta is a
  later phase. Until then, on a target with a merge queue, findings that would need growth are
  fixed instead.

#### 2.6 How it appears in the report

- **Admitted findings leave `findings`.** They are reported only under garita's extended
  `baselined`, a count per check. `suppressed` keeps the meaning agent-cli-kit RFC-3 §3 gives it,
  findings below `min_severity`, and does not count them. A check whose every error is admitted
  is `pass`, or `warn` if warnings remain.
- **A top-level `baseline`** in the extended contract holds the file's path, its git blob id on
  each side read, the totals `admitted`, `grown` and `stale`, and each grown tuple with the count
  its delta admitted. The receipt records the same, so a pass is evidence of which baseline
  admitted what.
- **A receipt that admitted growth proves no approval.** garita never reads the approval (§2.5),
  so a receipt whose `grown` total is above 0, at any trigger, shows only that garita admitted the
  delta and escalated the class. urzua's `gate:` evidence must not accept such a receipt on its
  own; it needs `garita/needs-person` at the same head beside it.
- **Stale entries.** An entry in the head's file whose count exceeds its matches in a file the
  check examined is a `baseline/stale` finding for the excess, with `fix` `garita baseline prune`.
  The files a check examined are the `{files}` garita passed it. An entry that matches nothing is
  the whole count. An entry whose `file` is absent at the head is stale for its whole count, at any
  scope, whether or not garita pairs it as renamed (§2.4).
  - **At commit and push,** staleness is judged only for entries whose file was in the check's
    `{files}`, so a `staged` run never calls an entry stale for a file it did not look at. A check
    with no `{files}` judges no staleness there.
  - **At ci and merge,** every check with entries in the baseline runs at scope `all`, whatever its
    triggers, and staleness is judged over every entry, since a spare count in a file no change
    examines would otherwise never go stale. An entry whose `check` the tip's config does not
    define is stale there too, since no check the target runs can use it. When the tip has no
    config, ci runs the head's, and the head's config defines the checks; otherwise every entry
    of an adopting change (§2.5) would be stale. A change that adds a check and its entries
    together therefore fails at ci: add the check first, with no trigger that fails on its
    existing findings, then its entries as an approved growth, then its triggers.

  Stale is a `warning` at commit and push, and an `error` at ci and merge (decision 1704), so a
  change that fixes a baselined finding removes its entry in the same change. A spare count that
  two changes leave on the target fails the next change's ci, which prunes it with no person
  (§2.5).

#### 2.7 Risk classes and budgets

- **Two changes to the class.** Classes come from paths (RFC-3 §3) and escalations (RFC-7). The
  baseline changes them in two ways: a shrink adds no class, and anything else at the path
  escalates to the highest (§2.5). Admitted findings touch neither. A check a class requires
  counts as passed when nothing is left after admission.
- **No-op is unchanged.** A check whose findings are all admitted still examined its files, so it is
  not a no-op. Its `examined` counts are the tool's own.
- **Budgets are unchanged.** A baseline skips nothing: every check runs in full, so it relieves no
  budget, and a slow check stays slow. The matching is garita's own time, counted in the trigger's
  budget. A check that runs at scope `all` at ci or merge for staleness (§2.6) costs what its full
  run costs.
- **Adoption is two ramps.** `enforce: false` (§1.3) lets the classes be observed before they
  block. The baseline lets the checks block on new findings only. A repository can leave each one
  on its own schedule.

### 3. The quickstart

`docs/reference/quickstart.md`, written when this RFC is accepted and tested like the template. It
reaches a green gate with no forge setup: no ruleset, no required check, no App and no CODEOWNERS
change. A green gate is `garita run` passing in the hooks and in the ci job.

A test runs its commands, in order, against a fixture repository with lint and type errors. The run
in step 5 must end in `pass`. For step 7 the test merges the adoption into the fixture's target
branch and runs `garita run --trigger ci --base <target>` on three branches: a clean change must
`pass`, a change adding a finding must `fail`, and a change that grows the baseline must `pass`
with the highest class, `source: escalated` and `needs_person: true`. A local run has no event and
no API, so the test supplies what §2.4 reads at ci: a bare repository as `origin`, a stub
`pull_request` event file whose `pull_request.head.sha` is the branch's head and whose base is the
target, and a stub API at `GITHUB_API_URL` that answers the branch read with the target's tip.
Each step names the command, the `next_action` an agent should expect, and what to do on any other
answer:

1. **Install,** pointing to `install.md`'s two forms, with and without `gh`.
2. **`garita init --dry-run`,** shown to a person, then `garita init`. In a gated session the
   second command ends the session (§1.2), so the person runs it or agrees to that. Review the
   config, set `baseline.approvers` to the team that may approve baseline growth or leave it empty,
   which approves none, and commit it on a branch, not the target.
3. **`garita doctor`,** and fix each local finding it reports, such as a missing tool or ignored
   receipts. Its forge findings are hardening for step 8. An agent lists them in its report to the
   person, with their ids, and goes on. That includes `doctor/rulesets-unreadable`, which RFC-11
   §3 keeps at `error` whatever `enforce` says: a token that cannot read the forge does not stop
   the first green gate either.
4. **`garita hooks install`.**
5. **The first run,** `garita run --trigger push`. If it fails on findings that already exist, run
   `garita baseline write`, commit the file, and run again.
6. **A ci job,** added in the adopting change. It is a workflow file, not a forge setting. Name it
   `garita/ci` and run it on `pull_request` (`opened`, `synchronize`, `reopened` and `edited`, so
   a retarget runs it again against the new target). It checks out
   `${{ github.event.pull_request.head.sha }}` with full history, not the default merge ref, and
   runs `garita run --trigger ci --base origin/<target>`, where `<target>` is the pull request's
   target branch, which RFC-3 §3 requires so that the target's policy, and now its baseline, is the
   one read. Its token needs `contents: read` to read the target tip from the API (§2.4). A job
   that checks out the merge ref gets `baseline/unreadable`, with this step as its `next_action`.
   Pass `--actors` when a native check reads the approvers (README).
7. **Merge the adopting change.** The gate is green: the hooks and the ci job pass, and every
   finding that existed is admitted. Branches cut before adoption rebase onto the target first
   (§2.5).
8. **Later:**
   - **Harden the forge before `enforce: true`.** `garita doctor --base <target>` reports what the
     forge does not yet
     enforce: a required `garita/ci`, `garita/needs-person` and its poster, code-owner review, and
     CODEOWNERS with the `/.garita/baseline.json` line (RFC-11 §3, as amended). These are
     warnings to act on, not steps before the first green gate (decision 1976). Until they are
     done, nothing on the forge requires a person, for growth or any other need; garita still
     reports the class and the escalation on every run.
   - `enforce: true` once the forge is hardened and the reported classes look right.
   - `garita baseline prune` whenever a stale entry is reported.

## Phases

- **Phase 1:** `init` with `--dry-run`, and `doctor`'s `garita init` hint. Done when a test shows
  `init` writing a config for the fixture, its `--dry-run` writing nothing, and `init` adding the
  `.oxlintrc.json`, `tsconfig.json` and ESLint config it detected to `risk.protected`.
- **Phase 2:** the baseline: `write`, `prune`, matching, the report keys, growth's escalation in
  the class judgement with `baseline/grown` and its delta, ci's reading of the three sides from the
  API and isolated reads, the shrink exception, the CODEOWNERS carve-out, growth as a need of
  `garita/needs-person`, `doctor/ci-not-required` and `doctor/baseline-approvers-short`, and
  RFC-12's session row; then the quickstart with its test, which needs `baseline write`. Done when
  the fixture reaches `pass` by following the quickstart alone, with no forge setup and its
  existing findings admitted, and in a test:
  - each of these fails at ci: a new finding, a grown tuple's findings beyond its delta after the
    target pruned it, a symbolic link whose target text is valid baseline JSON, a directory or a
    `100755` file at `.garita/baseline.json`, a duplicate entry, an unknown key, a file not in
    garita's layout, a `file` of `./src/a.ts` or `../a.ts`, a spare count, a forged fingerprint, a
    stale entry, an entry for a check the tip does not define, and an entry whose `file` is absent
    at the head, paired as a rename or not;
  - each of these is `baseline/unreadable` at ci: a job that checks out the merge ref, a
    target-tip read that fails, and a head with two merge bases with the target;
  - a setup step that moves `refs/remotes/origin/<target>` to the head changes nothing: ci's
    numbers equal those of the same run without the move;
  - a target that moves between checkout and the API read is not `unreadable`: ci fetches the tip
    the API returned;
  - two changes that each fix one of an entry's two findings and run `prune` merge cleanly, and
    the next change's ci reports the spare count stale;
  - at push, a check with no `{files}` reports no stale entry, and a check with entries runs at ci
    though its triggers leave out `ci`;
  - after the target prunes a tuple in a file an open pull request did not touch, that pull
    request still passes at ci without a rebase, and one that touched the file is held to the
    tip's count;
  - a rename with an identical blob moves its entries in ci, the poster and `prune` alike; a rename
    with edits, or two added paths sharing the deleted path's blob, moves none;
  - a change that renames a file and leaves its entry's path unrewritten has a stale entry, an
    `error` at ci and a `warning` at push, and passes once `prune` rewrites it;
  - PR1 renames `a.ts` to `b.ts`, keeps `a.ts: 5` and adds `b.ts: 5`: the head's sum of 10 is
    grown and escalates, and ci reports `a.ts` stale. After `prune` leaves only `b.ts: 5`, a
    shrink, PR1 has no escalation and merges. PR2 then adds a new `a.ts` with 5 fresh findings,
    and they fail at ci as new;
  - `prune` merging two entries into one tuple never raises a count or a severity;
  - a change that grows the baseline is judged the highest class, with `source: escalated` and a
    `baseline/grown` entry in `matched_by`, at every trigger and under `enforce: false` too, and a
    head config that drops or edits any setting cannot lower it; a prune, a path-only rename
    rewrite and a deletion of the file add no class; a symbolic link, a directory or a `100755`
    file at the path, and a changed `version`, with or without a grown tuple (`baseline/changed`), escalate
    to the highest class; the path itself adds no class through `match`, so a change touching only
    the baseline and lower-class paths reports `source: escalated`;
  - when two merge-base entries map to one tuple, the larger count and the higher severity are
    taken;
  - `garita/needs-person` fails for an unapproved growth, a growth with fewer distinct approvers
    from `baseline.approvers` than the larger of the highest class's `approvals` at the merge base
    and the tip, an empty `baseline.approvers`, and an `OrganizationAdmin` entry, which is
    refused; it fails, approved or not, for a symbolic link, a directory or a `100755` file at the
    path and for `baseline/changed`; it passes for an approved growth, and a shrink adds no need;
  - an adopting change, whether or not it touches paths outside `.garita/**`, passes at ci with no
    stale entry and no escalation;
  - a change to `.garita/Baseline.json` is not the exception and stays protected, and needs a code
    owner, since CODEOWNERS matching is case-sensitive and the carve-out line does not match it;
  - `doctor` reports `doctor/ci-not-required` for a configured tip that does not require
    `garita/ci`, `doctor/baseline-approvers-short` for an empty `baseline.approvers` or one with
    fewer eligible members than `approvals`, `doctor/codeowners-baseline-owned` for a line that
    gives the path owners, and `doctor/baseline-carve-out-unsupported` for a `required_reviewers`
    rule that matches the baseline.
- **Later, outside this RFC:**
  - **Growth through a merge queue,** binding the `merge_group` commit's baseline to the head's
    reviewed delta applied to the queue base.
  - **Forge hardening as a `doctor` warning** before a repository hardens its forge, which RFC-11
    §3 designs (Amends).

## Open questions

1. **Tool upgrades and other message drift.** A tool that rewrites its messages makes every entry
   stale and every finding new at once. So does renaming a check, since `check` is in the tuple,
   and so does a message that carries a machine-specific path, such as an absolute path or a home
   directory, which differs between a laptop and ci. Accept that and regenerate as an approved
   growth, record the tool's version per entry and match on rule and file alone across a version
   change, let `prune` carry a renamed check's entries over, or normalise such paths in the
   message before matching?
2. **Owner and expiry.** Should an entry carry an owner and an expiry date, after which it is
   stale, so the file cannot hold old findings forever?
3. **Which class growth escalates to.** This RFC fixes it at the highest class, the one the path
   has without decision 1704's exception. RFC-7 lets a `risk.escalate` entry name the class
   instead. A lower class would make growth cheaper than any other change to `.garita/**`; should
   a repository be able to choose one?

## Non-goals

- Migrating another hook manager's configuration into garita's.
- Inferring checks by running tools, or from a CI workflow's steps.
- Baselining a whole failing check, which is quarantine and RFC-1's open question 5.
- Admitting findings by line, by path pattern or by rule across a repository. `min_severity` already
  covers a rule's severity.
- Budgets written by `init`.
- Forge setup in the quickstart: rulesets, required checks and the poster's App are hardening that
  `doctor` reports (RFC-11 §3).

## References

- RFC-1 §2 (scopes, base candidates), §3 (configuration, `min_severity`), §5 (output, `suppressed`,
  `fingerprint`), §7 (`doctor`, `hooks install`), §8 (receipts) and §12 (phases); its open
  questions 4 and 5.
- RFC-2 §3: an adapter's findings and their fingerprints.
- RFC-3 §3: classes, the built-in protected set, `enforce`, and the policy read from both sides.
- RFC-7 §2, §4 and §5: the escalation pass inside the class judgement, its findings, and the
  escalated class.
- RFC-9 §1 (the template) and its open question 2.
- RFC-11 §1, §3, §4 and §6: content-based needs, `doctor`'s forge checks and coverage,
  `required_reviewers`, `garita/needs-person` and its poster.
- RFC-12 §1: the session's row for built-in protected paths, its Bash-write stop, and its isolated,
  hash-checked reads.
- RFC-13: `garita judge`'s session checks.
- agent-cli-kit RFC-1 (base contract, `describe`) and RFC-3 §3 (`suppressed`).
- `docs/reference/install.md`, `docs/reference/config-template.yaml`.
- `rust/crates/garita-core/src/adapter/fingerprint.rs`, `rust/crates/garita-io/src/doctor.rs`.
