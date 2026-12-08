# Changelog

## 0.4.0 (2026-12-08)

### Breaking Changes

#### A run that passed under 0.3 can fail, get a higher class or need a person under 0.4.

Path matching folds case and Unicode normalisation, so more paths match `match`, `protected` and the built-in protected patterns than before, which can raise a change's class. A configuration with a glob longer than 4,096 bytes, one whose brace expansion exceeds 64 KiB, or one with 1,024 or more brace alternatives is refused, and so is a `native` check with `via` or `partition`.

### Features

- Path matching folds case and Unicode normalisation (RFC-12 §3), in `garita risk` and `garita policy` alike. Each path is matched against `match`, `protected` and the built-in protected patterns twice: exactly, and with path and pattern NFC-normalised and fully case-folded, so `.Agent/x` matches `.agent/**`, `é` matches whether precomposed or decomposed, `K` (KELVIN SIGN) matches `k`, and `ß` matches `ss` and `SS`. The two results combine per field: the class the policy's order ranks higher, `needs_person` if either needs a person, the larger `approvals` and `requires`, and `author_counts` only if both allow it, so the result never asks for less than the exact match did. More paths can match a pattern than before, which can raise a change's class or turn a session write from `allow` to `refuse`. In `garita policy`, a `matched_by` entry only the folded match found has `folded: true`.
- `garita judge` runs its session checks: urzua's gate command gets each path's proposed bytes on stdin with `--stdin-path=<path>`, at the work tree's root, and `--config=<work tree>/.urzua/config.yaml` when its `describe` declares one configuration file and the gate takes `--config`, so urzua never looks for a configuration above the work tree. It reads the tool's `describe` once per call, checks its contract major as `garita run` does, and refuses a tool whose gate command declares no `--stdin-path` (urzua before 0.4.17) as `check-not-run`. urzua discovers its configuration in the work tree, so a run starts only when every configuration file its `describe` declares is, in the work tree, byte for byte what the run's commit holds; otherwise that run is `check-not-run`, naming the commit. Each run stops at its session timeout, 3 s for urzua, and the call at 10 s. A missing binary is `check-missing`, a signal `check-crashed`, an unreadable `describe` `check-unreadable`, and another contract major `check-unknown`. A session tool's `status` word is its own (agent-cli-kit RFC-7 §5): `not-run` is `check-not-run`, and otherwise `blocking`, which the report must carry, and the findings decide; a report whose exit code and `blocking` disagree, or that blocks with no error, is `check-unreadable`, and a run that examines fewer paths than it was given is `check-quiet`, with no exception for urzua without `globs`. A tool whose configuration cannot be passed as exactly one `--config` is `check-not-run` rather than left to discover it, and urzua runs with garita's environment less every `GIT_*` and `URZUA_*` variable. A native tool may now be given bytes on stdin.
- `garita policy --git-dir <dir> --work-tree <dir> --root-id <dev>:<ino> --base <commit> --path <p>...` answers, for each path, what an agent harness does before a write lands there: `allow` or `refuse` (RFC-12 Phase 1). It reads the policy at the merge base of HEAD with `--base` and at `--base` itself, combined as `garita risk` combines them, through a private git dir that reads the repository's objects and nothing else: never its config, replace refs, grafts or commit graph, and never the work tree's or HEAD's `.garita/config.yaml`. `--base` must be a full commit id. Each path's answer gives its `class`, `source`, `needs_person`, `matched_by`, `mode` and the `reason` naming the row that decided it. A path is refused when it is not canonical, holds a symbolic link in any existing component, names a file with more hard links than the paths asked for it, or the root's `<dev>:<ino>` differs from `--root-id` (`not-canonical`); when a segment spells `.git` for HFS+, NTFS or an 8.3 short name, or it sits under a `.git` that the tip records as no submodule (`git-dir`); when the policy is unreadable, an unknown key or no merge base among the causes (`unreadable`); when it matches a built-in protected pattern (`built-in-protected`); and when it needs a person (`needs-person`). Otherwise it is `allow`. A class may set `session: refuse | ask`, `refuse` when omitted; `ask` is not honoured yet, so it answers `refuse`. A query needs git 2.45 or later and stops at 10 seconds with `not-run`; any `not-run` answer refuses every path. `garita describe` declares the command safe.
- `garita run` runs native checks (RFC-2 §6). A check declared `native: <tool>` reads the tool's `describe` once per run, compares the major of its `contract_version` with garita's own, and runs its gate command (the one named `check`, else its only gate command). `urzua` is the first such tool. The scope is passed as agent-cli-kit RFC-3 §6 says: nothing at a scope of `all`, `--base <ref>` when the run has a base ref and the command takes one, else nothing when the change deletes a file the check's `globs` select, else those files as paths relative to the check's `cwd` when the command takes them (a `no-input` skip when none match, and an `outside-root` finding for any outside the `cwd`), else nothing, so the tool checks everything. The report is read unchanged: findings keep their file, line, column and fix, with rule ids prefixed by the tool's name, and `examined` is the tool's own. An `error` finding in a report that does not block is reported at `warning`, since whether a finding blocks is the tool's decision. Exit 2, or a `not-run` status at exit 0, makes the check and the run `not-run` with the tool's `error` and `error_kinds`. A report that says it blocks blocks even at exit 0, with a `<tool>/exit-mismatch` error, and a `not-run` status at exit 1, or a report whose `tool` names another tool, is `<tool>/unrecognized-output`. A native check that takes paths and is skipped for `no-input` meets a class that requires it, as a `run` check with `{files}` does. A tool that cannot start, has no readable `describe`, has no gate command, or speaks another major of the contract is `not-run`; the last also gets a `contract-version` finding naming both versions. A report that cannot be read is a `crash` at exit 0 and a `<tool>/unrecognized-output` error at any other exit, and a tool killed at its timeout is a `crash`, as for any check. A native check takes no `via` or `partition`. `garita doctor` no longer reports `doctor/form-unsupported` for a native check: it reports `doctor/tool-missing` or `doctor/tool-not-executable` when the tool does not resolve, `doctor/native-describe` when its `describe` cannot be read, and `doctor/contract-version` for another major of the contract, reading each tool's `describe` once.
- `garita run --actors <file>` forwards a file the CI host wrote, such as the pull request's author and approvers, to native checks as `--actors=<absolute path>`. Only a run with a base ref passes it, and only to a native check whose gate command declares `--actors` in its `describe`, as urzua 0.4.17's does; native checks that do not declare it and adapter checks run unchanged, and `garita judge` never passes it. A run without a base ref ignores the flag and does not check the file. On a base-ref run garita never reads the file: it checks only that it is a regular file outside the work tree, and refuses, as a usage error, one inside the work tree or reached through any symlink that lies there, since a change under review could have committed it. The file is only as trustworthy as the run, since a change can add checks that rewrite it, so CI should write it where the run's checks cannot. When no check ran with the file, and the run ended without an error, the run reports an `actors-unused` info finding. `garita describe` lists the flag.

#### `garita judge` gives one verdict, `allow` or `refuse`, for the proposed content of each path (RFC-13 Phase 1). It takes `garita policy`'s pins and either agent-cli-kit RFC-7's judge query on stdin, each path's content as base64, or `--path` and `--content` pairs, where `--content` names a file or `-` for stdin. It runs RFC-12's policy query, then the checks marked `session` at the merge base and the tip, on the proposed bytes, never the work tree's. The report carries RFC-7's `verdict` (`kind`, `bound` with each path's sha256, `base`, `person`, `whom`, `why`, `reasons`), garita's own `judge` key with each path's `kind`, `reason` and `verdict`, and the session checks under `checks`. It exits 1 for `refuse` and 2 for `not-run`, which a bad pin, a path given twice, a path without content or the 10 s ceiling gives. Content over 1 MiB for a path, or 10 MiB in all, refuses every path with `garita/bad-input`.

A check gains `session`: `true`, `false` or `{ timeout }`. It is `true`, with 3 s, for `native: urzua` and off for every other check. Setting it on a check with `via`, on a check whose tool takes no content as input (every `run` and `builtin` check in this version), or on a check of a kind other than `lint`, `format` or `records` is a configuration error. Until urzua reads its configuration at a commit, every path a session urzua check owns is refused with `garita/record-in-session`, and a call with urzua in session is refused unless the policy protects `.urzua/**`. Each check failure is `refuse`: `check-missing`, `check-crashed`, `check-timeout`, `check-unreadable`, `check-not-run`, `check-unknown`, and `check-quiet` when a check examines fewer paths than it was given. A session check's globs, and the refusal of a path under `.urzua/`, match a path exactly or folded: simple case folding with the code points HFS+ ignores dropped, so `docs/ADR/x.md` and `docſ/adr/x.md` are still `docs/adr/**` records and `.URZUA/config.yaml` is still urzua's configuration on a case-insensitive file system. An `exclude` matches exactly, so folding never drops a path. NFC normalisation and full case folding follow with #114's matcher. A check defined alike at both commits runs under each, and both results count. A session tool's `status` must be `pass`, `warn` or `fail` (`fail` with no error is `check-unreadable`), and its `examined` counts `paths`, else `files`, else `records`. A `--content` file is read within the call's ceiling, and reading stops once the contents pass 10 MiB in all, so one that never opens, such as a FIFO with no writer, ends the call `not-run`. A finding that names a decider group (`needs`, or urzua's `diff.decider-required`) is `refuse`. This build has no runner for native tools, so urzua in session answers `check-not-run` until that runner ships.

`garita describe` declares `judge` as safe, with its stdin document and `queries: ["judge"]`. A finding may carry RFC-7's `needs`.

#### `garita policy` speaks agent-cli-kit RFC-7's harness contract. It reads the query document (§3) on stdin when neither `--base` nor `--path` is given: `query` must be `policy`, `base` a full commit id, and `person` a login or null, which the answer echoes. garita's pins `git_dir`, `work_tree` and `root_id` are its own keys there, each given once, in the document or as its flag. A `judge` query, `content` in a policy query, a path given twice, an unknown key, an empty path list or a document over 8 MiB answers `not-run` with `error_kinds: ["usage"]`. The flags keep working beside it.

The answer follows the policy report (§4), and the output shape changes. Each entry's `mode` is now `kind`, with no alias, and an `ask` entry carries `whom`; `ask` is still not honoured, so every path that needs a person is `refuse`. `policy` gains `schema: 1`, `base` and `person`, and drops `tip`, which `base` replaces; `merge_base`, `class`, `source` and `matched_by` stay as garita's own keys. `examined` counts `paths`. When any entry is not `allow` the report is `fail`, `blocking` and exits 1; otherwise it passes and exits 0.

`garita describe` declares `policy`'s stdin as `{format: json}` and the queries it answers as `queries: ["policy"]`, the key RFC-7 §9 reserves. The released agent-cli-kit v1.1.1 schemas are vendored under the contract tests, and `make contract` validates garita's policy reports, judge reports and query documents against them.

### Fixes

- `garita policy` checks that the merge base is reachable from `--base` through hash-checked commits with one `git cat-file --batch` process, asking for a generation of commits at a time, instead of one process per commit. A branch whose merge base is thousands of commits behind `--base` now answers well inside the 10 second limit instead of running out of time as `not-run`. A missing or forged commit still makes the policy unreadable.
- Updates `serde_json` to 1.0.157 for its stack-overflow advisory, and `pin-project-lite` past a yanked release.

## 0.3.1 (2026-12-02)

### Features

#### `clean-tree` and `test-weakening` checks run, and `garita doctor` no longer reports them as unsupported.

A `clean-tree` check fails when the working files are not the tree being judged: HEAD's at `push`, `ci` and `merge`, the index's at `commit`. Each path git reports as modified, deleted, changed in type, unmerged, or untracked and not ignored is a `clean-tree/dirty` finding at `error`, with `file` and `repro_argv`.

garita reads the working tree from a git directory of its own, made in the temporary directory and removed afterwards, which reaches the repository's objects through an alternate and holds a new index read from the tree. git there reads no system, global or repository config, no `$GIT_DIR/info/attributes` or `info/exclude`, no `core.attributesFile` or `core.excludesFile`, and none of the repository's index bits (`assume-unchanged`, `skip-worktree`) or stat cache; the filesystem monitor, untracked cache, `core.ignoreStat`, case folding, Unicode precomposition and sparse checkout are off, and `core.fileMode` and `core.symlinks` are on. So no filter driver runs, and nothing a check writes into `.git` changes what is read.

Attributes come from the judged tree alone (`GIT_ATTR_SOURCE`): a `.gitattributes` in the working tree that the tree does not hold changes no comparison. What is ignored is decided by the `.gitignore` files in the working tree, and ignored files are listed too. A `.gitignore` or `.gitattributes`, in any case, that the tree does not hold is a `clean-tree/dirty` finding whether or not it is ignored; garita also looks each one up on disk the way git opens it, in the root, every directory the tree holds and the parent of every path git lists, so a name a case-folding filesystem maps onto it is found too. A tracked `.gitignore` that changed is dirty like any other file. Excludes kept only in `$GIT_DIR/info/exclude` or a global excludes file, such as `.DS_Store` or `.idea/`, are not read, so those files count as untracked under `clean-tree`; commit them to a `.gitignore` to keep them out. A tool cache that ignores itself with its own `.gitignore`, such as `.pytest_cache/`, `.ruff_cache/` or `.mypy_cache/`, fails the check with that `.gitignore` reported, unless a committed `.gitignore` ignores the directory.

`core.autocrlf` is the repository's value as the run starts, read before any check runs, so a check that sets it cannot hide an edit. The conversions the tree's own attributes declare (`text`, `eol`, `ident`, `working-tree-encoding`) still apply, since git compares through them; no other configured conversion does. A tree that sets `filter=lfs` on any path, read with `git check-attr` from the tree, makes the check `not-run`, naming those paths, since the LFS filter is not run. A file another filter would change on checkout counts as modified. `clean-tree` needs git 2.41 or later, the first whose `GIT_ATTR_SOURCE` reads attributes from a tree; with an older git it is `not-run`, naming the version.

Each submodule is read the same way, in its own git directory of garita's, against the commit the tree records for it, so its own index and config cannot hide an edit either; a submodule that is not checked out makes the check `not-run`. A tree that tracks a path under `.garita/receipts` is `not-run`; otherwise the untracked files garita writes there are left out. When git reports nothing, every tree path must also be listed in its directory under exactly its own name; a filesystem that folds case or normalization so that two tree paths share a file, or a rename is hidden, makes the check `not-run`.

The check runs after every check of every stage that ran, so a file any of them writes fails it. Every check runs in its own process group, and the group is killed when the check ends, so a background process a check leaves cannot write after it; one that starts a new session escapes this. `examined.files` counts the paths of the tree and its submodules, and an empty tree is a `no-op`. git is killed with every process it started at the check's timeout, which is a `crash`.

A `test-weakening` check in `checks` runs the escalation's pass with the check's own `tests`, `expected`, `skip_markers` and `assertions`, against the merge base with `--base` (at `commit`, HEAD when no base ref is found), on HEAD or, at `commit`, the index. Its findings are the pass's, at `info`, carried by the check. `examined.files` counts the paths it can read, those of the tree and of the change that match `tests` or `expected`, so a change that touches no test passes with the tree's count, and when there are none it reports `no-op`. With no merge base it is `not-run`, a failure to read the diff is `not-run`, and running past its timeout is a `crash`. It decides nothing about the class. When the class requires either check, the merge base's definition is used.

`native` checks are still `not-run`, and `doctor/form-unsupported` now names only them.

#### With no merge base, the change's class is unreadable whatever its own config declares: `risk` has a null class, `source: base-unreadable` and `needs_person: true`, with a `risk-unreadable` finding at `info` saying why. Before, a head without a `risk` section got a null `risk`, so a change that deleted the section in a shallow clone, an unrelated history or a checkout with no base ref was given no class.

Check outcomes only change when the head declares `risk`. In that case, as with any unreadable class, the change's own blocking checks are required, so a `no-op` fails and a `crash` is an `error`. A config without `risk` keeps its check outcomes with no merge base and only reports `needs_person: true`, with an empty `required` and null `reached` and `met`, in `garita run` and `garita risk` alike. A repository with no commit on any ref has a null `risk`, even when its config declares `risk`; before, a declared `risk` made it unreadable. At `commit` with no `--base`, when no merge base is found, the index is judged against HEAD's policy, and `push` and `ci` judge the commits again.

#### A change is judged by the policy at its merge base and the policy at the target branch's tip, so where a branch was cut from no longer picks a weaker policy. The tip is the commit the base ref names: the `--base` ref as given, so the caller must name the real target branch, and in CI pass the pull request's target branch as `--base`; without `--base` the tip is the first base candidate found, which may not be the target. The ref is read once, and its commit gives both the merge base and the tip. When the tip declares `risk` and the merge base does not, or the tip's config cannot be read, the class is unreadable: `risk` has a null class, `source: base-unreadable` and `needs_person: true`, with a `risk-unreadable` finding at `info`, and the change's own blocking checks are required. When both declare `risk`, each matches the change and runs its own `escalate` entries, and the stricter result is reported: the class the tip ranks higher, `needs_person` and `enforced` when either side has them, the larger `approvals` and `requires`, and `author_counts` only when both allow it. A merge base class the tip no longer has is unreadable. The required checks are both sides' together. A check the tip requires runs with the tip's definition, even when the merge base requires it too, and the run uses the tip's trigger settings, scope and budget among them; a check only the merge base requires keeps the merge base's definition. A `risk/check-from-base` finding names each check the tip requires that the change lacks or defines otherwise. When only the merge base declares `risk`, its policy applies as before.

A git error while finding the merge base, reading HEAD for a staged change or checking for any commit is unreadable and requires the change's own blocking checks; before, it was taken for a missing merge base, which requires none when the change's config has no `risk`.

## 0.3.0 (2026-12-01)

### Breaking Changes

#### A run that passed under 0.2 can fail or need a person under 0.3.

A required, enforced check that examined nothing is an error. Under a `risk` policy, a change touching a `.tla` or `.qnt` file gets the highest class, and a change that weakens tests escalates its class when a `risk.escalate` entry matches it. A configuration using `stages`, `risk.escalate` or `builtin: regenerated` is refused by 0.2.

### Features

#### TLA+ and Quint specifications are protected by default.

The built-in protected set gains `**/*.[tT][lL][aA]` and `**/*.[qQ][nN][tT]` (`.tla` and `.qnt` in any case), beside `.garita/**` and `.github/workflows/**`, so a change touching such a file matches the highest declared class whatever the policy's `match` says, and `risk.matched_by` names the built-in pattern. A repository with a `risk` policy at its merge base gets a higher class for changes to such files when it upgrades; a repository without one gets no class, so nothing changes for it. `docs/reference/config-template.yaml` is a starting policy to copy: three classes (`routine`, `standard`, `guarded`), `enforce: false`, and a `protected` list covering specs, verification and acceptance locks, and dedicated test-runner configuration files.

#### A `regenerated` check fails when a committed generated file is not what its generator writes from the tree.

A check with `builtin: regenerated` takes `generate`, the generator's argv as a list or as a string split like a `run` string with no shell and no placeholder; `paths`, the globs naming the generated files, required and not empty; and `env`, the names of variables passed through to the generator. These keys are valid on no other check. The check extracts the tree being judged (the index's at `commit`, HEAD's at the other triggers) from git objects into a new temporary directory outside the repository, with no `.git`, writing each blob as stored with its executable bit and each symlink as a symlink, and applying no attribute, filter or end-of-line conversion. It deletes the files matching `paths`, runs the generator there under the check's timeout with only `PATH`, `LANG`, `LC_ALL`, `TZ`, `TMPDIR`, `RUSTUP_HOME`, `RUSTUP_TOOLCHAIN` and the names in `env` passed through, `HOME` set to a new empty directory, `GIT_CEILING_DIRECTORIES` set to the directory's parent and every other `GIT_*` variable cleared, then compares byte for byte with the committed blobs and removes the directory, whatever happened. The working tree and the index are never written.

Its findings are `regenerated/differs`, `missing` and `extra` (`error`, each with `file`, the generator as `fix` and `fix_argv`, and `repro_argv`, a new finding key that re-runs the check), `generator-failed` (`error`), `submodule-skipped` (`info`, naming each submodule entry, which is not written) and `outside-paths` (`info`, listing the files outside `paths` the generator created, changed or deleted). `examined.files` counts the files compared; when `paths` matches nothing on either side the check reports `no-op`. The check's output holds the generator's output and a unified diff of each differing file. A generator that cannot start is `not-run`, one killed at its timeout is a `crash`, and a tree garita cannot read or write, such as one with a `..` or `.git` path component, is `not-run`. When the class requires the check, its `generate`, `paths` and `env` are the merge base's. `garita doctor` no longer reports a `regenerated` check as unsupported; the other builtins still do not run.

garita's own configuration gains `contract-sums`, which regenerates the vendored contract's `SHA256SUMS` at `push` and `ci`.

#### Checks run in stages, and a failed stage skips the stages after it.

A top-level `stages` list names the stages in the order they run, and a check's `stage` key places it in one; a check without `stage` runs in the last stage. The checks inside a stage still run in parallel. When a check in a stage fails or could not start, no later stage starts: each of its checks is reported `skipped` with a `stage-blocked` finding at `info` that names the failed stage and its failing checks, and `next_action` re-runs the failing checks alone. With `budgets.stages: skip`, a stage that would start after the trigger's budget is spent is skipped with the stages after it: each skipped check gets a `stage-budget-skipped` finding at `info`, the run gets a `stage-budget` finding at `error` (a `warning` when every skipped check is advisory), so the run fails, and `next_action` runs the skipped checks by name. A check in a later stage whose form this garita does not support is skipped the same way, not reported `not-run`. The default, `budgets.stages: run`, starts every stage however long the earlier ones took. When the merge base's `risk` policy is readable, `budgets.stages` is read from the merge base, as the trigger's budget is, and a required check keeps the merge base's `stage`. The report gains `stages`, one entry per declared stage with its `status` (`pass`, `warn`, `fail`, `skipped` or `empty`), `skipped_by`, `duration_ms` and `checks`, and each check's entry gains `stage`. A configuration without `stages` runs and reports exactly as before.

#### A change that weakens its tests escalates its risk class.

The `risk` section gains `escalate`, a list of entries that each name a pure builtin in `rule` and a declared `class`. The one builtin that may escalate is `test-weakening`, alone or with one of its rule ids, such as `test-weakening/skip-added`. An entry carries its own settings: `tests` (required globs naming the test files read), `expected` (globs naming golden files, snapshots and contract examples), `skip_markers` and `assertions` (regular expressions added to the defaults for Rust, JavaScript and TypeScript, and Python), and `timeout` (30 seconds when omitted). A pattern that does not compile, an unknown or impure builtin, and an unknown rule id are configuration errors.

While garita judges a change's class, it reads `escalate` from the merge base and runs each entry over the diff of HEAD against the merge base, or of the index at the commit trigger. Nothing in the head's configuration reaches the pass, so a change cannot drop, narrow or quiet it, and it runs on every run, named runs included, and under `garita risk`. Its findings are run findings at `info` with a file and line: `test-weakening/deleted-file`, `deleted-test`, `skip-added`, `assertion-removed`, `binary-changed`, and `unavailable` when the pass fails or runs past its timeout, at which point its git processes are killed. A submodule under `tests` or `expected` whose commit changed is `binary-changed` whatever the repository's or `.gitmodules`' submodule settings say, a path that is not UTF-8 is read by its bytes, and a matched path the pass's own diff does not list is `unavailable`. They do not change the run's status. The class becomes the higher of the class the paths match and the class of every entry a finding matched; a pass that could not run escalates every entry. `risk.source` is `escalated` when an escalation set the class above the paths' class, and each finding that set the class joins `risk.matched_by` with its `rule`, `path`, `line`, the entry's rule as `pattern`, and `class`.

A `builtin: test-weakening` check in `checks` takes the same settings except `timeout`. Like every builtin check in this version it is not run, and it decides nothing about the class.

### Fixes

#### An observed class that misses a requirement reports a `risk` finding.

While a class is observed (`enforce: false`) and `risk.met` is `false`, the run carries one run-level `risk` finding at `info` saying the class's required checks were not met, in the report and in the receipt. It names each required check that ran and did not pass, with its status: `fail` (a crashed or timed-out check counts as `fail`), `not-run`, or `skipped`, so a required check demoted at commit is named as `skipped`; a required check that the merge base's definition gave no file is met and is not named. The run's status and exit code do not change, and an enforced class, a `met` of `true` or `null`, and a repository without a `risk` policy emit no such finding.

#### A required check that examined nothing fails its class.

A check the class requires that exited zero but carries a `no-op` finding, because its tool reported examining none of its files, now counts as `fail` in `risk.required`, so `risk.met` is `false` instead of `true`. Under an enforced class its `no-op` finding is an `error`, as a crash is, and the run fails. While the class is observed (`enforce: false`) the finding keeps its `warning` severity, the run's status and exit code do not change, and the `risk` finding at `info` names the check as `fail`. A check that is not required keeps its `no-op` warning, and an empty `examined` from an adapter that reports no count, such as the exit-code adapter for a plain command, is not a no-op and stays met.

The same holds for a `via: turbo` task with no execution record.

#### A required check skipped for no input by the merge base's definition meets its class.

When the merge base's policy is readable and its own definition of a required `{files}` check selects none of the paths the class was matched on, such as a docs-only change under a policy that requires a Rust check, the check's `no-input` skip now meets the class: `risk.met` is `true` and `risk.reached` counts it. Those paths are every one the change touches against the merge base, including deleted and typechanged paths and both sides of a rename, so a change that deletes or renames away a covered file, or turns it into a symlink, does not meet. Its entry in `risk.required` keeps the status `skipped` and gains `met_by: "no-input"`, so a consumer can tell it from a check that ran and passed. While the class is observed, the `risk` finding no longer names such a check as `skipped`. Any other skip, such as `demoted` or a stage skip, a check without `{files}` whose partition roots match no directory, a `no-input` skip while the merge base's policy is unreadable, and a skip under `--files`, still leaves the class unmet.

#### One empty unit no longer fails a required check that examined something, and is reported as `empty-unit`.

A check's `no-op` finding is the whole check's verdict. RFC-1 §5: "The counts are the whole check's, summed across its units, so one empty unit among others that examined something does not make a no-op", and "an empty `examined` from an adapter that reports no count is not one". So a check examined nothing when its summed `examined` reports a count and every count is zero, or when every partition, batch or turbo task was itself a no-op (it found no files, or has no turbo execution record). Only then are its units' findings `no-op`: an `error` on a required check under an enforced class or on a non-zero exit, a `warning` otherwise, and a `fail` in `risk.required` either way (decision 403). Otherwise each unit that examined nothing gets an `empty-unit` finding at the same severity, which on a zero exit never fails a class requirement, so `risk.required`, `met` and `reached` follow the check's own status. A run that is clean but reports no count, such as a silent oxlint run (RFC-2 §3) or a turbo task whose log the adapter cannot read (RFC-2 §5), raises neither finding and leaves the summed counts as they are.

## 0.2.2 (2026-11-29)

### Fixes

#### A check the class requires runs as the merge base defines it.

When the merge base declares a readable `risk` policy, the checks it requires at the trigger come from the merge base's `.garita/config.yaml`, along with the top-level keys each one inherits. The run also takes the trigger's scope and budget from there. This applies to `risk.required` and to the checks `garita run` runs. A required check the change removes or edits still runs, or is listed, by its merge-base definition, and an `info` finding `risk/check-from-base` says the change's edit was not used. `risk.required` lists every check the merge base requires, so a run that leaves one out, or stops before it runs, has a `risk.met` of `null`, and a required check that failed makes `risk.met` `false` even while another has no status. A check only the change declares still runs as declared but is not required, so it cannot make `risk.met` true. A partitioned check with no directory left to run in is skipped with a `no-input` finding instead of passing. With no policy on the merge base, or one that cannot be read, the run uses the change's own checks and settings as before.

#### A required check that crashed or timed out fails its class.

A check the class requires (the merge base's required check when its policy is readable, or the change's own blocking check when it is not) that crashes or is killed at its timeout gets a `crash` finding at `error`, whatever `on_crash` says, so the check fails, `risk.met` is `false` in the report and the receipt, and the run fails. While the class is observed (`enforce: false`), the `crash` finding keeps its `on_crash` severity and `risk.met` is still `false`: the check is listed as `fail` in `risk.required` even though its entry in `checks` says `warn`. A check the class does not require, and every check in a repository without a `risk` policy, keeps its `on_crash` severity. `risk.met` and `risk.reached` are `null` when the class requires no check at the trigger, and `garita risk` always leaves both `null`, since it runs nothing.

## 0.2.1 (2026-11-28)

### Fixes

#### A risk report says approvals were not checked.

`risk.met` covers only the systems a class requires, so it is `true` for a class that requires only system 0 whatever the class's `approvals`. `risk.approved` is `null`, because garita does not read who approved a change.

## 0.2.0 (2026-11-27)

### Breaking Changes

#### garita describes its commands, and its reports follow the agent CLI contract's run profile.

`garita describe` prints one JSON object naming each command, its profile, whether it writes, and the scopes it accepts. A finding about the run itself, such as a budget or a widened scope, no longer carries `check`; a `check` that is present names an entry in `checks`. A check may now be named `garita`.

#### garita prints nothing but its report.

The summary on stderr is gone; the report on stdout is the only output. A receipt that could not be written, read or pruned is now an `info` finding about the run instead of a line on stderr.

#### garita declares its inputs, gives each next command as arguments, and keeps a check's output out of its findings.

- `garita describe` declares each command's arguments, garita's environment variable, its configuration file, that no command reads standard input, and that garita has no log.
- Every report carries `next_action_argv`, the next action as a program and its arguments, null when `next_action` is null. A finding with a `fix` carries `fix_argv`.
- A `not-run` report carries `error_kind`: `usage`, `config`, `environment` or `internal`. A usage error, including one with no command or an unknown one, is a `not-run` report whose `error` is one sentence naming the argument, with no usage text; a panic in any command is one of kind `internal`, and nothing reaches stderr.
- A finding's `message` is one sentence. What the check's command printed is on its entry in `checks`: `output_tail`, the end of its output, for a check that failed, warned or could not run; `output`, the path of the full output; and `output_notable`, the lines picked out as the likely reason. Under `via: turbo` a task's lines in `output_notable` start with the task's name.
- `doctor` no longer suggests appending to `.gitignore` as its next action, since that takes a shell redirection.
- The hooks are format 3: when `garita` is not on PATH, a hook prints a `not-run` report, with `error_kinds`, as one JSON line on stdout and exits 2. Run `garita hooks install` once in each repository to get it; `garita doctor` reports a format 1 hook as outdated until then.

### Features

- garita conforms to agent CLI contract 1.1.0, the final release of 1.1, vendored at its tag.

#### `garita risk` prints a change's risk class alone.

It reads git and the config, runs no check and writes no receipt. It prints a report with `risk` set and no checks, choosing its base as `garita run --trigger push` does, or from `--base`. `required` lists the checks the `ci` trigger runs, with no status. It answers `pass` whenever it could match, including when the merge base declares no policy or its policy cannot be read, and `not-run` when there is no repository or no config. `garita describe` declares it safe.

#### A change is matched to one of the repository's risk classes, and the run report says which.

A `risk` section in `.garita/config.yaml` lists the classes, lowest first, and the paths each covers. `garita run` reads the policy from the merge base, so a change cannot lower its own class, and reports `risk`: the class, how it was set, the paths that set it, how many people must approve, and whether the checks that ran passed. `.garita/**` and `.github/workflows/**` always match the highest class. When the merge base's policy cannot be read, the class is `null`, a person must approve, and the run goes on. A report says `risk: null` when the merge base declares no policy. A class may not yet require a system above 0.

### Fixes

- A format 2 hook, written by a build between releases, is still garita's: `garita hooks install` upgrades it to format 3 without `--replace`, and `garita doctor` reports it as outdated until then.

#### A `not-run` report names every kind of reason in `error_kinds`.

`error_kinds` replaces `error_kind`: an array, never empty, each of `usage`, `config`, `environment` and `internal` at most once and in that order. A run stopped by a mistyped check name and an unsupported check reports `["usage", "config"]`, where it reported only `usage`.

#### A formatter's "no files" message is never read as a file.

Run through a task runner, oxfmt's "no files" message arrives on the same stream as its file list, where it was read as an unformatted file. It is now recognised on either stream, and a line that is a sentence is never taken for a path.

#### The README shows how to install a release.

It no longer says nothing is released, and gives the one command that installs the latest release with its build provenance checked.

#### Reports name paths relative to the repository.

A path inside the repository, or inside its git directory, is written relative to the repository root in `error` and in garita's own messages, such as `.garita/config.yaml` or `.git/hooks/pre-commit`; outside a repository the error says "the current directory" without its path, and a path outside stays absolute. A name given to `garita run` that is not a check no longer gets a `checks` entry or an output file; the report stays `not-run` with a `usage` error naming each unknown name.

## 0.1.1 (2026-11-23)

### Fixes

#### An install script that verifies what it installs.

One command downloads the release for your platform and checks its build provenance with `gh`, or a sha256 you pin, before it installs anything. See `docs/reference/install.md`.

#### Failures read clearly, and lint run through a task runner reports file, line and rule.

For a failing check, the summary shows the most telling line it can find. Lint run through a task runner is read from each package's ordinary lint output. A task that fails is named, and a task the runner keeps no log for is handled. A check that examined nothing is always reported, as an error when its tool also failed.

Checks run through a task runner run one at a time and cannot read each other's results. An output-format flag for oxlint given to the task runner itself, before `--`, is reported as a configuration error. A check can set `min_severity` to keep its tool's lower-severity findings out of the verdict; they are counted instead. A failing command's message keeps lines that look like errors from anywhere in its output, plus the last lines of both its error and normal output. When two checks fail, one suggested command re-runs both, and it passes `--files` only to checks that take files.

## 0.1.0

First version.
