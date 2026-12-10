---
Stable-Id: 01M8M12SYS99M14523C5ESZX56
Status: Accepted
Date: 2026-11-29
Accepted-on: 2026-11-29
Author: beauwilliams
---
# 8 — A regenerate-and-diff check

> **Accepted, 2026-11-29.** The maintainer accepted this record, in answer to "Mark garita's
> RFCs 6-10 Accepted?": "accept all five now" (decision 388). Amended 2026-12-10: Phase 1 merged
> before Phase 0; see Phases.

## Summary

Some files in a repository are written by a program from other files in it: checksums, generated
code, expected output. When such a file is committed, two things can go wrong. It goes stale, because its
inputs changed and nobody ran the generator. Or it is edited by hand, so it no longer says what the
generator would. This RFC adds a builtin check, `regenerated`, that extracts the tree being judged
into a temporary directory, deletes the generated files there, runs the generator, and fails when
what it writes differs from what is committed. Each finding names a differing file and gives the
argv that reproduces it.

garita writes nothing to the user's tree, which keeps RFC-1 §10. With RFC-9, generated files split
in two: one that can be regenerated from the tree is held to its generator by this check, and one
that cannot is a protected path that needs a person to change.

This needs garita to run builtins, which it does not do today (RFC-7 §7).

## Amends

- **RFC-1 §3.** The list of builtins gains `regenerated`, and a builtin gains keys of its own
  (`generate`, `paths`, `env`). Today `BUILTIN_FORBIDS` (`config/parse.rs:49`) rejects input keys on
  every builtin, and the check-key list has none of these; each builtin's own keys become valid on
  that builtin only.
- **RFC-1 §5, garita's extended contract.** A finding gains `repro_argv`, and the `regenerated/`
  rule ids are garita's own.

## Motivation

**Generated files are claims, and nothing checks most of them.** A committed checksum file says
"these are the hashes of those files". A committed generated module says "this is what the
generator writes from that schema". Each is true when written and goes on being trusted after it stops being true. An
agent that edits the input and not the output, or the output and not the input, leaves a claim that
reads as correct.

**This repository has generated files, guarded by hand or not at all.**

- `scripts/contract-check.sh:30` recomputes the vendored contract's checksums and compares them with
  the committed `rust/crates/garita-core/tests/contract/SHA256SUMS`:
  `sha256sum -- *.schema.json | diff - SHA256SUMS`. That is a regenerate-and-diff check written as
  one line of a script, run only where the script is run, with no finding a reader can act on. It
  proves only that the checksums agree with the schemas in the same tree: a change that edits both
  passes it. The link to the upstream contract is the commit `VERSION` names, which the contract
  action in `.github/workflows/checks.yml:150-152` and `scripts/conform.sh:22` read. Regenerating
  that link means fetching the upstream commit, which this check does not do.
- `CHANGELOG.md` is written by the same workflow from changesets that are deleted once consumed, so
  it cannot be regenerated from the tree at all.

**This check is for pure functions of the tree.** A generated file qualifies when the generator,
given only the files in the tree, writes the same bytes every time. A lockfile does not: resolving a
manifest from nothing picks the newest versions the registry has that day and needs the network.
`knope.toml` notes that preparing a release leaves `rust/Cargo.lock`'s member versions stale; the
check for that is the tool's own, `cargo metadata --locked`, which fails when the lock would change,
as an ordinary `run` check. It is not a `regenerated` check and this record does not cover it.

**Regenerating in place is the wrong fix.** A check that ran the generator in the working tree would
rewrite the user's files, which RFC-1 §10 rules out and `clean-tree` exists to catch, and it would
judge whatever happened to be in the working tree, not the change.

## Proposal

### 1. Configuration

```yaml
checks:
  contract-sums:
    builtin: regenerated
    generate: [sh, -c, "cd rust/crates/garita-core/tests/contract && sha256sum -- *.schema.json > SHA256SUMS"]
    paths: ["rust/crates/garita-core/tests/contract/SHA256SUMS"]
    on: [push, ci]
```

- **`generate`** is the generator's argv, as a list, run from the temporary directory's root. A
  string is also accepted and split by the rules of a `run` string (RFC-1 §2), with no shell. A
  generator that needs a shell names one, as the first example does.
- **`paths`** is a list of globs naming the generated files, required and not empty.
- **`env`** is an optional list of environment variable names passed through to the generator (§3).
- These three keys are this builtin's own and valid on no other check. A `regenerated` check also
  takes the keys any builtin takes: `kind`, `budget`, `on_exceed`, `on`, `advisory`,
  `min_severity`, and `stage` once RFC-6 lands. Builtins reject `cwd` (`BUILTIN_FORBIDS`,
  `config/parse.rs:49`), and there is no per-check `timeout` key: its timeout is RFC-1 §4's,
  `timeout.factor` times its budget, else its trigger's, else ten minutes.
- **Why `paths` and not `globs`.** On every other check, `globs` filters the trigger's changed files
  into the check's input, and a check whose `{files}` match nothing is skipped (`no-input`). A
  generated file goes stale when its inputs change and it does not, so filtering on the generated
  paths would skip the check in exactly the case it exists for. `paths` names the files to compare,
  and the check runs whatever the change touched.

### 2. How it runs

1. garita writes the tree being judged into a new temporary directory outside the repository,
   from git objects: `git ls-tree -r -z <tree>` lists every entry, and `git cat-file --batch`
   gives each blob's bytes, written as they are stored. A file keeps its executable bit and a
   symlink stays a symlink; a submodule entry is not written, and a `regenerated/submodule-skipped`
   finding at `info` names it. `git archive` is not used, since it applies the tree's
   `export-ignore` and `export-subst` attributes, and neither is `git checkout-index`, since it
   applies end-of-line, filter and encoding conversions. The tree is the head commit's at `push`,
   `ci` and `merge`, and at `commit` the index's, from `git::tree_of_index`: the tree garita reports
   as `tree` (RFC-1 §5) and judges the class on (RFC-7 §3). The directory has no `.git`: it shares
   no hooks, configuration or refs with the repository.
2. It hashes every file in the directory.
3. It deletes every file matching `paths`.
4. It runs `generate` there, with no shell, with the environment of §3 and the check's timeout.
5. It hashes every file again and compares: each file matching `paths` with the committed blob,
   byte for byte, read from git objects and never from the working tree, and every other file with
   its hash from step 2.
6. It removes the directory, whether the generator passed, failed, crashed or timed out.

Deleting the generated files first means a file the generator no longer writes is missing
afterwards and reported as `extra`, and a generator that only updates what exists cannot pass by
leaving a stale file alone. A generator that needs its own previous output is not a pure function
of the tree, and is not one this check is for.

A generator that needs git (`git describe`, `git ls-files`) fails here, because there is no
repository. That is reported as `generator-failed`, and the generator must take its input from the
files instead.

### 3. The generator's environment

The generator gets an allowlist, not garita's environment:

- `PATH`, `LANG`, `LC_ALL`, `TZ` and `TMPDIR`, passed through;
- `HOME` set to a new empty directory, removed with the temporary directory;
- `RUSTUP_HOME` and `RUSTUP_TOOLCHAIN`, passed through, and `RUSTUP_HOME` set to the user's own
  `~/.rustup` when it is unset and that directory exists, so the toolchain shim still finds its
  toolchains under the empty `HOME`; other toolchain homes go in `env`;
- `GIT_CEILING_DIRECTORIES` set to the temporary directory's parent, so a git command the generator
  runs cannot find an enclosing repository;
- the names in the check's `env`, passed through.

Every other `GIT_*` variable is cleared, and a `GIT_*` name in `env` is a configuration error. A
hook sets `GIT_DIR`, `GIT_INDEX_FILE` and others at the commit trigger, and a generator that
inherited them would read and write the user's repository. No token reaches the generator unless `env` names it, and a variable named in `env`
that holds a credential is the repository's choice, visible in its configuration.

**What this does and does not guarantee.** garita writes nothing to the user's tree, index or refs.
The generator is code from the head tree and runs as the user, with the user's permissions. garita
does not sandbox it. Nothing in its environment or working directory points at the repository, and
that is all: it can still read and write any absolute path the user can, such as `~/.config` or the
checkout's `.git/config`, which in CI may hold a persisted credential. When a `regenerated` check is
read from the merge base, as RFC-3 §3 reads a required check, its `generate` argv is the base's,
but the script it names is still the head's. A change that edits the generator and the generated
file together passes, as it should; what it changed is in the diff, and a generator under a
protected path needs a person to change. At the timeout garita kills the generator's process
group, so a descendant that calls `setsid` leaves the group and can outlive the run.

### 4. What it reports

| Rule | Severity | Raised when |
|---|---|---|
| `regenerated/differs` | `error` | A file matching `paths` differs from the committed one |
| `regenerated/missing` | `error` | The generator wrote a file matching `paths` that is not committed |
| `regenerated/extra` | `error` | A committed file matches `paths` and the generator did not write it |
| `regenerated/generator-failed` | `error` | The generator exited non-zero |
| `regenerated/submodule-skipped` | `info` | The tree has a submodule entry, which is not written |
| `regenerated/outside-paths` | `info` | The generator created, changed or deleted files outside `paths`, by hash, listed in the message |
| `regenerated/too-large` | `error` | A committed blob or a file the generator wrote under `paths` is over 100 MiB; the check is `not-run` |

Each file finding carries `file`, the generator as `fix_argv` (the finding contract's array form,
agent-cli-kit RFC-4), and, in garita's extended contract, `repro_argv`. `too-large` carries
`repro_argv` and no `fix_argv`, since running the generator does not make a file smaller:

```json
{
  "check": "contract-sums",
  "severity": "error",
  "rule": "regenerated/differs",
  "file": "rust/crates/garita-core/tests/contract/SHA256SUMS",
  "message": "differs from what the generator writes at 1b29de5: 1 line changed",
  "fix_argv": ["sh", "-c", "cd rust/crates/garita-core/tests/contract && sha256sum -- *.schema.json > SHA256SUMS"],
  "repro_argv": ["garita", "run", "contract-sums", "--trigger", "push"]
}
```

- **`fix_argv`** is the generator, which, run in the user's own tree, rewrites the file. garita names
  it and does not run it there, as RFC-1 §10 says of every fix.
- **`repro_argv`** re-runs the check, which prints the same findings from a fresh directory. The
  check's `output` file (RFC-1 §5) holds the generator's output and a unified diff of each file.
- **`examined`** is the number of files compared. A check whose `paths` match nothing on either side
  is a `no-op` finding (RFC-1 §3), never a pass.
- A generator that cannot be started is `not-run`, and one killed at its timeout is a crash
  (RFC-1 §1).

### 5. Pairing with protected paths

- **Regenerable from the tree** (checksums, generated code): a `regenerated` check. A
  stale file fails, and so does a hand edit, since the generator does not reproduce it. A change
  that edits the input and runs the generator passes with no person involved.
- **Not regenerable from the tree** (a changelog built from consumed changesets, a vendored copy's
  record of the upstream commit it came from): a protected path, so a hand edit is routed to a
  person. RFC-9 Phase 2 proposes that garita's own configuration protects `CHANGELOG.md` and the
  vendored contract's `VERSION`, `SHA256SUMS` and schemas. Until then they are not protected.

### 6. Cost

Extracting a tree copies every file, and a generator that builds runs with a cold build directory.
That makes a `regenerated` check a `ci` check for most generators and a `push` check only for cheap
ones, which its budget and `on` say. garita shares no build cache into the directory: a cache is the
task runner's (RFC-1 §10), and a generator that wants one names its variable in `env`.

## Phases

- **Phase 0: builtins run,** as RFC-7's Phase 0. It was written to come first, and Phase 1 merged
  before it (decision 445, the maintainer's): Phase 1 as #72 (e2fc6ef, 2026-11-30) and Phase 0 as
  #76 (d02de85, 2026-12-01). RFC-6 lands first if the check is to be placed in a stage.
- **Phase 1:** `regenerated` with `generate`, `paths` and `env`, the extracted directory, the
  environment allowlist, the six rules and `repro_argv`. It merged as #72, ahead of Phase 0 (#76),
  by decision 445. Done when garita's own `.garita/config.yaml` holds the `contract-sums` check, a
  test shows it failing on a hand-edited `SHA256SUMS`, failing on a schema whose checksum line was
  deleted, and passing on a regenerated one, and the working tree and index are unchanged after
  each.

## Open questions

1. **Generators that need the network or git.** `VERSION` can only be regenerated by fetching the
   contract at the commit it names. Should a `regenerated` check be able to declare that it needs
   the network or a repository, so it runs only at `ci`, or does such a file always belong under
   protection instead?
2. **Sharing the directory.** Several `regenerated` checks at one trigger could share one extracted
   tree if their `paths` do not overlap and none writes outside them. Is the saving worth the rule?

## Non-goals

- Writing a regenerated file into the user's tree. garita names the fix and never applies it.
- Sandboxing the generator. It is the repository's own code, run with the user's permissions.
- Caching a generator's output or its build directory.
- Proving a generator is deterministic. A generator that writes different output twice fails, and
  that is the finding.

## References

- RFC-1 §2 (how a `run` string is split), §3 (`no-op`, `no-input`), §4 (timeouts), §5 (`output`,
  garita's extended contract), §10 (garita does not rewrite files).
- RFC-3 §3: required checks read from the merge base.
- RFC-6: `stage`. RFC-7 §3 and §7: the tree judged at `commit`, and running builtins.
- RFC-9: protected paths for generated files that cannot be regenerated from the tree.
- agent-cli-kit RFC-4: `fix_argv`.
- `scripts/contract-check.sh`, `scripts/conform.sh`, `.github/workflows/checks.yml`, `knope.toml`
  and `rust/crates/garita-core/tests/contract/`: this repository's own generated files.
