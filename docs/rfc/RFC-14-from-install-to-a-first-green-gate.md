---
Stable-Id: 01M9B0BA4Y46XMF2JY2QRTZB2F
Status: Draft
Date: 2026-12-08
Author: beauwilliams
---
# 14 — From install to a first green gate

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
   shrinks it needs no person. A change that grows it needs a person's approval, which
   `garita/needs-person` judges, since the forge cannot tell a shrink from a growth. ci admits
   growth only from the pinned App's latest check run, judged for the same target, merge base and
   head blob.
3. **A quickstart,** `docs/reference/quickstart.md`: install, init, doctor, hooks, the first run,
   a baseline when needed, and CI. §3 sketches it, and it is written once this RFC is accepted.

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
- **RFC-9, open question 2,** "whether `garita init` should write the template": yes, as §1.3 says.

This RFC also proposes the amendments below. Decision 1704 did not cover them; they are accepted
with this RFC or not at all.

- **RFC-11 §3, coverage.** The highest class's patterns still include the built-in protected set,
  but coverage leaves out `.garita/baseline.json`. `doctor` accepts exactly one form for it: the
  anchored line `/.garita/baseline.json` with no owners, after an owned line for `.garita/`. That
  line is not a `doctor/codeowners-gap`; any other line that takes ownership away from a
  `.garita/**` path still is. A line that gives `baseline.json` owners is a
  `doctor/codeowners-baseline-owned` finding at `warning`: the forge sees only that the file
  changed, so every prune would wait for a code owner, which decision 1704 rules out.
- **RFC-11 §6, needs with no static path.** Four changes:
  - A change to `.garita/baseline.json` that is not a shrink (§2.5) becomes a content-based need,
    met by approvals from the group open question 1 settles. CODEOWNERS cannot express it, since it
    depends on the file's content and not its path, so it passes decision 784's own test. The
    poster judges it from the merge base's, the tip's and the head's blobs of the file, read from
    git, and runs no head code. When no side but the head has `.garita/config.yaml`, the poster
    raises no growth need, as ci does (§2.5, Adoption).
  - `garita/needs-person` is a check run, not a commit status. A commit status records no App id,
    so a reader cannot tell the pinned App's status from one that head code posted with
    `statuses: write`. A check run records the App that created it: one created by head code in
    Actions carries GitHub Actions' App id, 15368, and only the creating App can update a check
    run. A ruleset that pins `integration_id` to the poster's App therefore cannot be met by head
    code, and a ci job can tell the two apart by `app.id` (§2.5).
  - The check run's output records the target branch, the merge-base commit, and the baseline's
    blob ids at the merge base, the tip and the head that it judged (`null` where absent), and
    names each need it judged and whether it is met. Only the pinned App writes it.
  - The poster also re-judges on a base change: a `pull_request` `edited` event whose `changes`
    include `base`. That event reaches a target-branch poster as the other events do.
- **RFC-12 §1, Bash writes and row 4.** The exact byte path `.garita/baseline.json`, when it is a
  regular, non-executable file with one link, gains a row before row 4: its `mode` is `allow`, with
  `reason` `baseline`, and a Bash write that leaves it in that state does not stop the session.
  Rows 1 to 3 still apply first. Every other spelling, a symbolic link, a directory, a path under
  it, or a file left executable is judged as before. §2.5, "In session", gives the reason.

## Decided

Decided by the maintainer on 2026-12-08 (decision 1704). The question was: "Draft RFC-14 (PR #131)
adds a committed finding baseline (.garita/baseline.json, protected). Q1: may a change that only
shrinks the baseline skip the protected-path rule? This amends RFC-3's 'nothing removes one'. Q2:
is a stale baseline entry an error at ci/merge and a warning at commit/push?" The answer was "a:
yes to both".

1. A change that only shrinks the baseline needs no person. That is the RFC-3 §3 amendment above:
   an exception to the protected-path rule.
2. A stale entry is an `error` at ci and merge, and a `warning` at commit and push (§2.6).

The decision covered no more than these two. How the forge and the session are made to honour the
first, the RFC-11 §3 coverage carve-out, the RFC-11 §6 changes and the RFC-12 §1 row, are this
RFC's proposals and are accepted with it.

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

#### 1.3 The risk section

`init` copies the `risk` section of `docs/reference/config-template.yaml` (RFC-9 §1) whole, its
`match` and `protected` lists included, with `enforce: false`. A pattern for a file the repository
does not have costs nothing. Classes are matched and reported from the first run, and they block
nothing until a person sets `enforce: true`. That is RFC-3's "observe before enforcing" applied to
adoption.

It also writes the setting that names who may approve baseline growth, empty. Until open question
1 is answered, the text calls it `baseline.approvers`, the recommendation. An empty setting
approves no growth, which fails closed. `config-template.yaml` gains the same setting, so the
template and `init` stay one source.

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

**garita takes the committed file** and fixes both faults. Growth needs a person (§2.5). Entries
for fixed findings fail ci (§2.6), so the file only shrinks between approved growths.

#### 2.2 Where it lives and what it holds

`.garita/baseline.json`, committed. It is under `.garita/**`, which RFC-3's built-in protected set
already covers, so it needs no new pattern and no repository can leave it unprotected. It is one
JSON object with two keys: `version`, which is `1`, and `entries`. Each entry holds `check`,
`rule`, `file`, `message`, `severity`, `count` and `fingerprint`, sorted by check, file and
fingerprint so a diff is readable. `garita baseline write` creates it from a run of every check at
scope `all`. It refuses to replace an existing file without `--replace`, as `hooks install` does.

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
  (`rust/crates/garita-core/src/adapter/fingerprint.rs`).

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

- **Read before anything runs.** garita resolves the merge base and the tip of `--base` to commit
  ids, reads the baseline's blob at each, and at ci and merge reads the approval (§2.5), all before
  any check runs. A check runs head code, and head code can move `refs/remotes/origin/*`, so nothing
  read after the first check is trusted.
- **Three sides, the smallest wins.** As with the policy (RFC-3 §3), garita reads the baseline at
  the merge base, at the tip of `--base` and at the head. For each tuple it uses the smallest count
  and the lowest severity of the three. A tuple missing from any side is not admitted. A head that
  grows the file admits nothing more for itself, except as §2.5 allows. A head that shrinks it is
  held to the smaller file at once.
- **Touched tuples.** A tuple the change touched is one whose count or severity differs between
  the head and the merge base, after renames, or that is absent at the merge base. A tuple the
  change did not touch has the same entry at the head as at the merge base, so the smallest of the
  three is the tip's or less, and the change can grow nothing through it.
- **The base without `--base`.** `push` uses RFC-1 §2's base candidates, as scope `changed` does.
  At `push`, `ci` and `merge`, no merge base, or a shallow clone that cannot reach it, is a
  `baseline/unreadable` finding. At commit with no `--base`, garita reads HEAD's committed file as
  the merge base and the tip, and the staged one as the head. A staged change cannot alter HEAD's,
  and push and ci judge it again.
- **Renames.** Every side's entries are moved to the head's paths before the smallest is taken,
  using the renames git reports between that side and the head; at commit with no `--base`, those
  between HEAD and the index. An entry for the old path and one for the new path are then one
  tuple with one count, the larger of the two on that side, never their sum. An entry in the head's
  own file whose path git reports as renamed is `moved`, not stale, and `prune` rewrites its path.
  garita pins how git finds renames and reads no git config for it: `--find-renames=50%` and a
  rename limit of 1000, with no copy detection. Past the limit git reports no renames, which moves
  no entry and so admits less, never more.
- **`garita judge`** applies the baseline to the session checks it runs (RFC-13). It reads the file
  at the merge base and at the tip, never from the work tree, as it reads the policy, so the
  session cannot admit its own findings.

#### 2.5 It shrinks freely and grows only with a person

- **Shrink.** `garita baseline prune` removes entries no current finding uses, lowers counts to
  the matches, and rewrites moved paths. It never adds a tuple, raises a count or raises a
  severity, so an agent may run it. It is the `next_action` of a stale entry. A change to
  `.garita/baseline.json` that only shrinks it needs no person (decision 1704). For that file it is
  not a touched protected path and adds no class, and the rest of the change is classed as usual.
- **What only shrinks means.** The exception covers the exact byte path `.garita/baseline.json`,
  in both matching passes, exact and folded (RFC-3 §3, decision 1058). A path whose bytes differ,
  even one that folds to it, stays protected in both passes. git's rename pairing does not join
  paths for this: a rename into or out of the path is a deletion of one path and an addition at
  the other, each judged on its own. At that path, the change only shrinks when all of these hold:
  - at the head, the path is absent or a regular-file blob of mode `100644`. A tree, a symbolic
    link, a gitlink or mode `100755` is not a shrink, whatever the content: a symbolic link's
    target text could itself be valid JSON, so this is decided from the tree entry's type and
    mode, never from a parse failure;
  - at the merge base, the path is absent or such a blob;
  - both sides read without a `baseline/unreadable` finding (§2.2) and have the same `version`;
  - every tuple in the head's file is in the merge base's, after the renames this change reports
    (§2.4), with no higher count or severity.

  A path-only rewrite of a reported rename is therefore a shrink, and so is deleting the file,
  which leaves an empty baseline. Anything else keeps the file protected. The smallest count
  already applies (§2.4), so a shrink can only make the gate stricter.
- **On the forge.** CODEOWNERS leaves the file unowned (RFC-11 §3, as amended), since the forge
  sees only a changed path and would ask an owner for every prune. A change to the file that is not
  a shrink is a content-based need of `garita/needs-person` (RFC-11 §6, as amended). The poster
  judges it from the three blobs it reads from git, so the forge requires a person for growth and
  for nothing else in this file.
- **In session.** RFC-12 §1 stops a session when Bash writes a built-in protected path, so
  `garita baseline prune`, run by an agent, would end the session that ran it. This RFC amends
  RFC-12 §1 for the exact path as a regular file, rather than routing prune through a judged write.
  The policy query takes paths, not content, so a judged write could not tell a prune from a growth
  either; it would need a content-judging query that RFC-12 does not have. Nor does the session
  gate need to: `garita judge` reads the baseline from the merge base and the tip, never the work
  tree (§2.4), so a session that grows the file admits nothing in session, and ci and
  `garita/needs-person` judge growth before it reaches the target. A symbolic link, a directory or
  an executable file at the path, and every other spelling, still stop the session.
- **Growth.** `garita baseline write --replace` can grow the file, and its report counts the
  tuples `added` and `removed`. A touched tuple whose head entry is absent at the merge base, or
  has a higher count or severity there, is grown, and raises `baseline/grown`. Growth is measured
  against the merge base because that is the diff a reviewer sees.
- **What an approval admits.** A reviewer approves the change from the merge base to the head, not
  from the tip. Say a tuple is 3 at the merge base, the target prunes it to 1, and the branch takes
  it to 4 with an approved "+1". Admitting the head's 4 would admit 3 more findings than the tip
  allows, and the reviewer saw one. So for a grown tuple garita admits
  `min(head, tip + max(0, head − merge base))`, counts taken after renames and a missing side
  counted as 0. Its severity is the head's when the head raised it over the merge base, and
  otherwise the lowest of the three. The approval admits exactly the reviewed delta, applied on top
  of whatever the target now holds, so the target's later prunes stay in force.
- **Why not require the merge base to be the tip.** That also closes the gap, but every approved
  growth would then fail whenever the target moves, and a rebase is a new push, which dismisses the
  approval. On a busy target the change could not land. The delta needs neither.
- **By trigger.** At commit and push, a grown tuple is admitted by the delta above and
  `baseline/grown` is a `warning`, whose `next_action` asks for approval on the pull request. The
  push that opens the pull request, the one that asks for approval, therefore passes. At ci and
  merge, `baseline/grown` is an `error` and the grown tuple falls back to the smallest of the three,
  unless the approval below is met, whatever `enforce` says. `enforce: false` cannot turn the guard
  off.
- **How ci reads the approval.** The ci job runs head code, so it holds only `GITHUB_TOKEN`. That
  cannot read team membership (RFC-11 §1), and RFC-11 §6 forbids the App's key in a job that runs
  head code. So the ci run does not judge the approval itself. It reads the `garita/needs-person`
  check run (RFC-11 §6, as amended), before any check runs, in three steps:
  1. **The pinned App.** From `GET /repos/{o}/{r}/rules/branches/{branch}` for the target branch,
     it takes every active rule that requires `garita/needs-person`. Every such rule must give the
     same non-null `integration_id`, and that id must not be 15368, GitHub Actions. A failed or
     partial read, no such rule, a rule with a null `integration_id`, two rules with different ids,
     or the id 15368 each leaves the need unmet. `GITHUB_TOKEN` cannot read classic branch
     protection, so a pin set only there is never seen, and growth fails closed. The quickstart
     therefore requires the status through a ruleset (§3).
  2. **The check run.** It takes the most recent check run named `garita/needs-person` from the
     pinned App at the head SHA, as `GET /repos/{o}/{r}/commits/{sha}/check-runs` returns it with
     `check_name`, `app_id` and `filter=latest`. Only a `completed` run with conclusion `success`
     counts. Any other state is unmet: missing, queued, in progress, failed, cancelled, unreadable.
     An earlier success followed by a later failure or a re-run in progress is unmet. A check run
     from any other App, GitHub Actions included, is ignored.
  3. **What it judged.** Its output must name baseline growth among the needs it judged met, and
     record the same target branch as the branch `--base` names, the same merge-base commit, and
     the same baseline blob id at the head as ci read itself. Otherwise the need is unmet. A check
     run judged for another target, such as one posted while the pull request still targeted
     `dev`, therefore admits nothing once it targets `main`, and the base-change event (RFC-11 §6,
     as amended) makes the poster judge it again. The tip's blob id need not match: the delta above
     is applied to the tip ci reads, so a target that moved on is handled by the arithmetic.

  The job needs `checks: read` beyond its usual read access. Head code cannot forge the check run:
  one it creates carries App id 15368, which step 2 ignores, and it cannot update the pinned App's
  run. When the need is unmet, the grown tuples are not admitted and `baseline/grown` stays an
  `error` whose `next_action` is to re-run the job once the check run passes. When it is met,
  `baseline/grown` drops to `info` and names the check run.
- **A bypass is not an approval.** A ruleset bypass of `garita/needs-person` by an actor in
  `risk.people` (RFC-11 §6) lets the pull request merge past that status, but leaves the check run
  failed. ci still reads it as unmet, admits no growth, and still errors. Landing growth without
  an approval takes a bypass of the ci job too, which skips every check in it.
- **Who may approve.** Open question 1. The poster reads the setting from the target tip only,
  never the head or the merge base. The head would let a change pick its own approvers. The
  merge base is an older state of the target that the tip has replaced: a team removed since
  should no longer approve, and taking the stricter of the two would let that old state veto a
  team the target has since added. The tip cannot be changed without a change to
  `.garita/config.yaml`, which is protected and needs a person. A tip with no approvers set leaves
  the need unmet.
- **Adoption.** When no side but the head has `.garita/config.yaml`, the target branch has no
  gate for the change to weaken. The head's baseline then applies to its own change, and
  `baseline/grown` is not raised. The poster uses the same rule and raises no growth need, so ci
  and `garita/needs-person` agree whether or not the ruleset requiring the status exists before
  adoption. The adopting change gets a green run. Because that change could baseline findings it
  introduces itself, it should touch only `.garita/**`. A run that adopts and also changes other
  files reports `baseline/adoption-mixed` at `warning`, naming them. Branch protection can require
  the job once it has reported, so the job becomes required after adoption merges.

The other design was to land growth in a baseline-only change before the job is required. It works
once, at adoption. After that, the only way through is bypassing the whole required job, which
skips every check in it, not only the baseline. Reading the approval keeps the other checks
binding and adds no approval channel garita does not already have.

#### 2.6 How it appears in the report

- **Admitted findings leave `findings`.** They are reported only under garita's extended
  `baselined`, a count per check. `suppressed` keeps the meaning agent-cli-kit RFC-3 §3 gives it,
  findings below `min_severity`, and does not count them. A check whose every error is admitted
  is `pass`, or `warn` if warnings remain.
- **A top-level `baseline`** in the extended contract holds the file's path, its git blob id on
  each side read, the totals `admitted`, `moved`, `grown` and `stale`, and the check run that met
  the growth need, if any. The receipt records the same, so a pass is evidence of which baseline
  admitted what.
- **Stale entries.** An entry in the head's file whose count exceeds its matches in a file the
  check examined is a `baseline/stale` finding for the excess, with `fix` `garita baseline prune`.
  An entry that matches nothing is the whole count. An entry whose file no longer exists, and is
  not moved, is stale at any scope. At commit and push, staleness is judged only for files the
  check examined, so a `staged` run never calls an entry stale for a file it did not look at. At
  ci, every check with entries in the baseline runs at scope `all` and staleness is judged over
  every entry, since a spare count in a file no change examines would otherwise never go stale.
  Stale is a `warning` at commit and push, and an `error` at ci and merge (decision 1704), so a
  change that fixes a baselined finding removes its entry in the same change and a spare count
  cannot admit a later finding.

#### 2.7 Risk classes and budgets

- **The class is unchanged,** except that a shrink of the baseline adds none (§2.5). Classes come
  from paths (RFC-3 §3), and admitted findings do not touch them. A check a class requires counts
  as passed when nothing is left after admission.
- **No-op is unchanged.** A check whose findings are all admitted still examined its files, so it is
  not a no-op. Its `examined` counts are the tool's own.
- **Budgets are unchanged.** A baseline skips nothing: every check runs in full, so it relieves no
  budget, and a slow check stays slow. The matching is garita's own time, counted in the trigger's
  budget. A check that runs at scope `all` at ci for staleness (§2.6) costs what its full run costs.
- **Adoption is two ramps.** `enforce: false` (§1.3) lets the classes be observed before they
  block. The baseline lets the checks block on new findings only. A repository can leave each one
  on its own schedule.

### 3. The quickstart

`docs/reference/quickstart.md`, written when this RFC is accepted and tested like the template. A
test runs its commands, in order, against a fixture repository with lint and type errors. The run
in step 5 must end in `pass`. For step 6 the test commits the adoption on the fixture's target
branch and runs `garita run --trigger ci --base <target>` on two branches: a clean change must
`pass`, and a change adding a finding must `fail`. Each step names the command, the `next_action`
an agent should expect, and what to do on any other answer:

1. **Install,** pointing to `install.md`'s two forms, with and without `gh`.
2. **`garita init --dry-run`,** shown to a person, then `garita init`. Review the config, set
   `baseline.approvers` to the team that may approve baseline growth (open question 1), and commit
   it.
3. **`garita doctor`,** and fix each finding it reports, such as a missing tool or ignored receipts.
4. **`garita hooks install`.**
5. **The first run,** `garita run --trigger push`. If it fails on findings that already exist, run
   `garita baseline write`, commit the file, and run again. At adoption neither side has a policy,
   so `risk` is `null` and garita asks for no person. Only the repository's branch protection
   might. Keep the adopting change to `.garita/**`; a run warns when it holds anything else.
6. **CI.** One job runs `garita run --trigger ci --base origin/<target>` with full history fetched
   and `checks: read` granted, so it can read the pinned App's `garita/needs-person` check run
   before admitting baseline growth (§2.5). `<target>` is the pull request's target branch, which
   RFC-3 §3 requires so that the target's policy, and now its baseline, is the one read. The job
   also runs on `pull_request` `edited`, so a retarget runs it again against the new target. Pass
   `--actors` when a native check reads the approvers (README). Require `garita/needs-person`
   through a ruleset pinned to the poster's App: ci cannot read classic branch protection, so a
   status required only there admits no growth. Where CODEOWNERS owns `.garita/`, add the line
   `/.garita/baseline.json` with no owners after it, exactly so, so a prune needs no code owner.
   Once the adopting change has merged, branch protection requires the job. Branches cut before
   adoption have a merge base with no baseline, which admits nothing, so they rebase onto the
   target first.
7. **Later:** `enforce: true` once the reported classes look right, and `garita baseline prune`
   whenever a stale entry is reported.

## Phases

- **Phase 1:** `init` with `--dry-run`, `doctor`'s `garita init` hint, and the quickstart with its
  test. Done when the fixture reaches `pass` by following the quickstart alone.
- **Phase 2:** the baseline: `write`, `prune`, matching, the report keys, `baseline/grown` with
  its delta and its reading of the check run, the shrink exception, RFC-11's coverage carve-out,
  the growth need in the poster and RFC-12's session row. Done when the fixture's existing findings
  are admitted, and in a test each of these blocks at ci:
  - a new finding, an unapproved growth, and an approval that would admit more than its delta;
  - a check run from the wrong App, and one from GitHub Actions at the head SHA;
  - rules on the target that name `garita/needs-person` with different `integration_id`s, or one
    with a pinned id and one with none;
  - a pull request that passed `garita/needs-person` for `dev` and was then retargeted to `main`;
  - a successful check run followed by a later failed one at the same head SHA;
  - a symbolic link whose target text is valid baseline JSON, a directory, and a `100755` file at
    `.garita/baseline.json`, each treated as not a shrink;
  - a duplicate entry, an unknown key, a `file` of `./src/a.ts` or `../a.ts`, and a `version`
    differing between the merge base and the head;
  - a spare count, a forged fingerprint and a stale entry;
  - a change to `.garita/Baseline.json`, which stays protected;

  and a rename and a deletion of the file do not. A bypass of `garita/needs-person` leaves an
  unapproved growth an `error` at ci.

## Open questions

1. **Who may approve baseline growth.** This is the maintainer's to decide. The options:
   - (a) reuse `risk.people`. RFC-11 §3 defines it as the bypass actors of the needs-person
     ruleset, which it calls the maintainer's to confirm, and it can hold `OrganizationAdmin`. Its
     `Team` entries would be the group, and `OrganizationAdmin` would not count, since it is not a
     team and its membership is read differently. Reusing it ties who may approve a growth to who
     may bypass the whole status.
   - (b) a separate `baseline.approvers`, a list of teams only, read from the tip.
     `OrganizationAdmin` is not accepted in it: an organization admin can bypass the status already
     if `risk.people` allows, and a growth approval is an ordinary review.

   A third option, the CODEOWNERS owners of `.garita/**`, is struck: it would make CODEOWNERS a
   second source of who a path needs, which decision 784 rules out, since garita's config is the
   single source.

   This record recommends (b): it keeps a bypass role and a review role apart, names teams as
   decision 784's "group X" does, and is one more key in the template. Until it is answered, the
   text says `baseline.approvers`.
2. **Tool upgrades and other message drift.** A tool that rewrites its messages makes every entry
   stale and every finding new at once. So does renaming a check, since `check` is in the tuple,
   and so does a message that carries a machine-specific path, such as an absolute path or a home
   directory, which differs between a laptop and ci. Accept that and regenerate as an approved
   growth, record the tool's version per entry and match on rule and file alone across a version
   change, let `prune` carry a renamed check's entries over, or normalise such paths in the
   message before matching?
3. **Owner and expiry.** Should an entry carry an owner and an expiry date, after which it is
   stale, so the file cannot hold old findings forever?
4. **A line-per-entry format.** One JSON object per line would let two concurrent prunes merge
   without conflict. Is that worth leaving plain JSON for?

## Non-goals

- Migrating another hook manager's configuration into garita's.
- Inferring checks by running tools, or from a CI workflow's steps.
- Baselining a whole failing check, which is quarantine and RFC-1's open question 5.
- Admitting findings by line, by path pattern or by rule across a repository. `min_severity` already
  covers a rule's severity.
- Budgets written by `init`.

## References

- RFC-1 §2 (scopes, base candidates), §3 (configuration, `min_severity`), §5 (output, `suppressed`,
  `fingerprint`), §7 (`doctor`, `hooks install`), §8 (receipts) and §12 (phases); its open
  questions 4 and 5.
- RFC-2 §3: an adapter's findings and their fingerprints.
- RFC-3 §3: classes, the built-in protected set, `enforce`, and the policy read from both sides.
- RFC-9 §1 (the template) and its open question 2.
- RFC-11 §1, §3 and §6: content-based needs, coverage, `risk.people`, `garita/needs-person` and its
  poster.
- RFC-12 §1: the session's row for built-in protected paths and its Bash-write stop.
- RFC-13: `garita judge`'s session checks.
- agent-cli-kit RFC-1 (base contract, `describe`) and RFC-3 §3 (`suppressed`).
- `docs/reference/install.md`, `docs/reference/config-template.yaml`.
- `rust/crates/garita-core/src/adapter/fingerprint.rs`, `rust/crates/garita-io/src/doctor.rs`.
