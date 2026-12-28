<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/assets/lockup-dark.svg">
  <img alt="garita" src="docs/assets/lockup-light.svg" width="300">
</picture>

garita decides how much review each change needs, from the paths it touches. Every change runs its
checks, and garita says whether a person must approve it too. Holding it until they do is GitHub's
part. Next, being tested: a risk score that lets routine agent changes through, with its misses
published.

When agents write most of the code, asking a person to review every change is the bottleneck.
garita sizes review by risk instead. A **risk class** is a level you declare in
`.garita/config.yaml`, with the number of approvals a change in it needs, and you map paths to
classes. You list the classes from lowest to highest; their names mean nothing to garita. A
**routine** path, such as docs, is in a class with no approvals: a change there needs only its
checks. A **protected path**, such as a workflow that gates merges or the release config, is in a
class that needs an approval: garita's report says `needs_person: true`. A change takes the highest
class of any path it touches.

GitHub holds the pull request, through CODEOWNERS, branch protection or the [`garita/needs-person`
check](docs/reference/needs-person-setup.md). If GitHub requires none of them, the change can be
merged without the approval. garita runs the checks that cover the paths a change touches, from
linters and tests to [urzua](https://github.com/urzuahq/urzua), which checks a repository's records,
at the narrowest scope that covers the risk. Agents, git hooks and CI all get the same machine-first
verdict: a `status`, typed `findings` and a `next_action`.
[decision-agent-kit](https://github.com/urzuahq/decision-agent-kit) provides the decision-model
checks garita can run, such as whether an agent's turn is really done.

## Status

In development. RFC-1 to RFC-4 and RFC-6 to RFC-10 are Accepted. RFC-11, RFC-12 and RFC-13 are
Drafts, though Phase 1 of RFC-12 (`garita policy`) and of RFC-13 (`garita judge`) shipped in 0.4.0.
Releases are on the [releases page](https://github.com/urzuahq/garita/releases), for Linux x86_64
and macOS on Apple Silicon.

- `garita run` works: it reads `.garita/config.yaml`, resolves the scope from git, runs the checks
  with no shell, reports any that took longer than the time you allow, saves a record of the run
  under `.garita/receipts` and prints one JSON verdict. It exits 0 when nothing blocks, 1 when
  something does, and 2 when it could not run. A failed check or a finding at `error` blocks. A
  warning does not, and neither does a missing approval: garita does not look for one itself, so
  it reports `needs_person: true` and still exits 0.
- Built-in adapters read oxlint, oxfmt, tsc, cargo and Vitest output, and any other command
  through its exit code. A task run through turbo is read from turbo's own run summary.
- The `cargo` parser reads `cargo clippy`, `check`, `build` and `test` with
  `--message-format=json`, which garita adds when the command lacks it. Each compiler
  diagnostic becomes a finding with its lint code as the rule (`clippy::needless_return`,
  `rustc/E0308`) and its file relative to the repository. A failed test becomes a
  `cargo/test-failed` finding with its panic message. Set `kind: test` on a test check, since the
  parser's default kind is `lint`:

  ```yaml
  checks:
    clippy:
      run: cargo clippy --workspace --all-targets --message-format=json -- -D warnings
      parser: cargo
    test:
      run: cargo test --workspace
      parser: cargo
      kind: test
  ```
- The `vitest` parser reads Vitest's JSON reporter. garita adds `--reporter=json` when the command
  has no `--reporter`, and has each run write its report to a private file of its own with
  `--outputFile.json`, unless the command names one; it never takes a report or its path from what
  the tests print. Each failed test is an error at its test file, on the line of its first stack
  frame in that file, and a test file that fails to load is one too. `examined.files` counts the
  test files; a run with no test files, or with every test skipped, is a no-op, not a pass. With
  `partition`, each package runs from its own directory and paths come back relative to the
  repository:

  ```yaml
  checks:
    test:
      run: vitest run --reporter=json
      parser: vitest
      partition: { by: dir, roots: ["packages/*"] }
  ```
- A check declared `native: <tool>` runs a tool that speaks agent-cli-kit's contract: garita reads
  the tool's `describe`, checks its contract version, runs its gate command and reads its report
  unchanged (RFC-2 §6). urzua is the first native tool.
- `garita hooks install` writes the `pre-commit` and `pre-push` hooks into the directory git uses,
  and does not overwrite a hook it did not write unless you pass `--replace`. `garita doctor` says whether the gate will run on
  this machine.
- The `risk` section of the config is the policy: the repository's own risk classes and the paths
  each covers. `.garita/` is always in the highest class, and so are the GitHub workflows unless
  `risk.release_builtin` lets them go. `garita run` compares two policies: the one at the merge
  base, the last commit the change's branch shares with the target branch, and the one on the target
  branch now. So a change can't loosen the policy it is judged by, and an old branch can't escape a
  newer one. It reports the stricter class, how many approvals it needs, and whether the checks it
  requires passed. Upper and lower case, or another Unicode spelling of a path, can't lower its
  class. In CI, pass the pull request's target branch as `--base`; without it garita guesses.
  `garita risk [--base <ref>]` prints the class alone: it runs no check and writes nothing.
  A submodule is one path, its folder. Cover it with a pattern that matches the folder:
  `vendor/x`, `vendor/x/**` or `vendor/*`, but not `vendor/x/*`, `vendor/x/src/**` or `**/*.rs`.
  List `.gitmodules` too, since a change of the submodule's URL touches only that file.
- `garita run --base <ref> --actors <file>` passes `--actors=<absolute path>` to each native check
  that takes it, such as urzua's, so the check can see the pull request's author and approvers from
  a file the CI host wrote. Such a check may fail over a missing approval, and then the run exits 1;
  garita itself never reads the file. It only checks that it is a regular file outside the work
  tree, not reached through a symlink inside it, since the change could have committed one there.
  Without `--base` the flag is ignored; when no check used the file, the run reports an
  `actors-unused` info finding. A change can add checks that rewrite the file, so in CI write it
  where the run's checks cannot, or let urzua judge who approved in a job the change cannot
  influence.
- `garita policy` answers, per path, whether an agent may write there in session (`allow`) or not
  (`refuse`), from the policy at the fetched target ref (`--base origin/main`, or its full commit id);
  nothing in the working tree or on HEAD changes its answer. With `--offline` it reads the ref
  as last fetched and says so. A policy it cannot read allows with a warning; a broken one
  refuses. It reads agent-cli-kit RFC-7's query document on stdin, or the same question as
  flags, and exits 1 when any path is not `allow`. `garita describe` lists its arguments. The
  answer steers the session; GitHub's required review on protected paths is the boundary.
- `garita judge` gives one verdict, `allow` or `refuse`, for the proposed content of each path:
  `garita policy`'s answer, then the checks the target ref marks `session`, run on the proposed
  bytes. A check that cannot run is a warning; a tool that exits non-zero refuses. It reads
  agent-cli-kit RFC-7's judge query on stdin, or `--path` and `--content` pairs, writes nothing
  and exits 1 for `refuse`.

To install the latest release, with its build provenance checked by `gh`:

```sh
tag=$(gh release view --repo urzuahq/garita --json tagName --jq .tagName)
curl -fsSL --proto '=https' --tlsv1.2 -o garita-install.sh "https://raw.githubusercontent.com/urzuahq/garita/$tag/scripts/install.sh" \
  && sh garita-install.sh --version "$tag"
```

[`docs/reference/install.md`](docs/reference/install.md) has the other ways to install, what the
script verifies, and how to build from source.
[`docs/reference/needs-person-setup.md`](docs/reference/needs-person-setup.md) is how to make GitHub
hold a change until a person approves.

## What a run can trust

`garita run` takes its checks from the work tree's `.garita/config.yaml`, except that a check the
target branch's policy requires runs with the target branch's definition. So a change can add a
check, or code, that runs beside a native check and alters what that check reads: the records, the
`--actors` file, or the tool binary the check names. Judge a security-relevant verdict, such as
urzua's on records and on who must approve, in a CI job that runs no code from the change.
garita's own CI does: its `records` job in `.github/workflows/ci.yml` runs urzua's gate action on
its own.

## Design

- [RFC-1](docs/rfc/RFC-1-garita-a-machine-native-gate-for-agent-authored-change.md): the gate, its
  configuration, time limits, output and run records.
- [RFC-2](docs/rfc/RFC-2-adapters-and-native-tools.md): adapters and native tools.
- [RFC-3](docs/rfc/RFC-3-systems-and-risk-classes.md): systems and risk classes; matching and
  reporting a class works, and the systems above 0 are a later phase.
- [RFC-4](docs/rfc/RFC-4-ci-and-releases.md): CI, changesets and releases.
- [RFC-6](docs/rfc/RFC-6-stages.md): stages.
- [RFC-7](docs/rfc/RFC-7-a-check-that-refuses-weakened-tests.md): a check that refuses weakened
  tests.
- [RFC-8](docs/rfc/RFC-8-a-regenerate-and-diff-check.md): a regenerate-and-diff check.
- [RFC-9](docs/rfc/RFC-9-protected-by-default-specs-locks-and-test-infrastructure.md): specs, locks
  and test infrastructure protected by default.
- [RFC-10](docs/rfc/RFC-10-a-bounded-model-checking-pilot-on-garita-core.md): a bounded
  model-checking pilot on garita-core.
- [RFC-11](docs/rfc/RFC-11-approvals-belong-to-the-forge.md) (Draft): GitHub, not garita, keeps
  the approvals.
- [RFC-12](docs/rfc/RFC-12-an-in-session-policy-query.md) (Draft): an in-session policy query.
- [RFC-13](docs/rfc/RFC-13-judging-a-proposed-edit.md) (Draft): judging a proposed edit.

garita's output follows the contract in
[agent-cli-kit](https://github.com/urzuahq/agent-cli-kit).
