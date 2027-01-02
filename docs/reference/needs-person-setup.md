# Setting up the needs-person check

`garita/needs-person` is a commit status that is green only when nothing in a pull request still
needs a person: a record or a protected path that urzua's gate covers, weakened tests, or a class
garita cannot read. [RFC-11 §6](../rfc/RFC-11-approvals-belong-to-the-forge.md) says why it works as
it does. This page is how to give it to a repository that merges into `main`.

**Symbolic links and submodules.** An added or changed link needs a person, unless it leads in one
step to a file of the repository. So do a link whose file the pull request takes away, and an added or
changed submodule. The person judges where it leads. An approval does not turn the check green for one
yet ([RFC-11, open question 1](../rfc/RFC-11-approvals-belong-to-the-forge.md)): merging it takes the
bypass. A file behind an unchanged link is judged by its own path alone.

## Before you start

Three things must be out first. Until they are, install the check but do not require it: it stays red
on every protected path, whoever approves
([BUG-18](../bugs/BUG-18-garita-needs-person-stays-red-on-a-change-to-a-gated-path-after-the-maintainer-approves.md)).

- A garita release after 0.7.0, which counts an approval from the people urzua lists by name.
- A urzua release after 0.5.2, which names the group and its people on `diff.decider-required`.
- A garita whose own `.github/workflows/needs-person.yml` runs that urzua without `--config`. Copy the
  file after that change, not before.

Give every record type that a gate covers `required_fields` in `.urzua/config.yaml`. That rule is how
urzua 0.5.8 and earlier say that a record's header could not be read, so for a type without it the
check can miss a decision in a header urzua can't parse. Set `type.record-outside-declared-dir` to
`error` too, or a record moved into a folder no type covers is only a warning.

## In a pull request, which an agent can write

1. **Protect the list.** `.urzua/config.yaml` names who may approve, under `authority.deciders`. Put
   it, `.garita/config.yaml` and `.github/CODEOWNERS` in all three places that name protected paths:
   `risk.protected` in `.garita/config.yaml`, in a class with `approvals` of 1 or more; a `paths` gate
   under `authority.gates` in `.urzua/config.yaml`; and `CODEOWNERS`. garita refuses a list that is not
   protected, and the check stays red. Protect `.github/workflows/needs-person.yml` the same way:
   whoever can change it on `main` can make the check green for everyone.
2. **Name who may bypass.** In `.garita/config.yaml`, under `risk`:

   ```yaml
   people:
     - { actor_type: OrganizationAdmin }
   ```

3. **Name the App,** once it exists: `doctor.needs_person_app: <App ID>` in the same file.
4. **Add the two workflows:** copy `needs-person.yml` and `needs-person-relay.yml` from this
   repository's `.github/workflows/`. garita builds itself from `main`, which another repository
   can't. So take out the `build` job and the step that downloads its artifact, and install a
   release in the `post` job, pinned by commit:

   ```yaml
   - uses: urzuahq/platform/ci/actions/install-garita@<commit> # <tag>
   - uses: urzuahq/platform/ci/actions/install-urzua@<commit> # <tag>
   ```

   Then call `garita` instead of `"$RUNNER_TEMP/garita/garita"`, take out the `chmod` line, make the
   `post` job's `needs` just `prs`, and give it the `if` the `build` job had, so that it is skipped when
   there is nothing to judge. Change nothing else: that the file runs from `main`, reads
   the pull request's files without running them, and mints the App's token last is what makes the
   status worth trusting.

Some of these files are protected, so the maintainer approves the pull request.

## On GitHub, which only the maintainer can do

1. **The App.** Use a GitHub App that does nothing but post this status, with no webhook and these
   repository permissions only: Commit statuses (read and write), Pull requests (read), Contents
   (read). One App can serve several repositories; install it on each. Whoever holds its key can post
   the status on every repository it is installed on, so never give the key to an agent.
2. **The environment.** Create an environment named exactly `garita-needs-person`. Under *Deployment
   branches and tags* choose *Selected branches and tags* and add one rule, the branch `main`, with no
   wildcard.
3. **The key.** Generate a private key for the App and store the whole PEM file as the secret
   `GARITA_NEEDS_PERSON_KEY` **of that environment**, not of the repository or the organization, where
   any workflow on any branch could read it. Delete the local copy.
4. **Two variables,** of the repository:
   - `GARITA_NEEDS_PERSON_CLIENT_ID`: the App's Client ID.
   - `GARITA_NEEDS_PERSON_OQ5_CONFIRMED`: `true`. With it, an approval turns the check green within a
     few minutes. Without it, an approval counts only at the next push to `main` or the next
     half-hourly run.
5. **Merge methods.** Allow squash merges only. A rebase merge puts every commit of a pull request on
   `main`, and a list of approvers in a half-way commit would then count as `main`'s.
6. **Require it, last,** once the checks below pass. Make a ruleset for `main` that holds only this:
   *Require status checks to pass*, with `garita/needs-person` and the App chosen as its source.
   Leave *Require branches to be up to date* as you like it. Put *Organization admin* on the bypass
   list. A bypass covers a whole ruleset, so no other rule belongs in it.

## Check that it works

- `garita doctor` reports what is missing: `doctor/needs-person-not-required` until the last step,
  and `doctor/status-unpinned` when the App, the environment or its branch rule is wrong.
- A pull request that changes only code gets a green `garita/needs-person`, posted by the App and not
  by GitHub Actions.
- A pull request that changes a protected path, opened by the agents' App, is red. After a listed
  person approves its latest commit, it turns green.
- A pull request opened into another branch has no status. When its base is changed to `main` it is
  judged.

## A pull request the maintainer opens

The author of a change never counts as its approver, and neither does whoever pushed last. Where the
maintainer is the only name on the list, a protected change in a pull request they opened can't turn
green. In order of preference:

1. **Let the agents' App open it.** The maintainer writes the change, or asks for it, on any branch.
   An agent opens the pull request as the App and pushes the last commit as the App. The maintainer is
   then neither author nor last pusher, and approves it like any other. This needs no bypass and
   loosens nothing.
2. **A second person on the list.** Someone else the maintainer trusts with the same decisions
   approves it. It must be another person. A second account of the maintainer's own would let one
   person be both sides, which the rule is there to prevent. Adding a name is itself a protected
   change.
3. **The bypass.** An organization admin merges past the ruleset. `garita doctor` reports it
   afterwards as `doctor/merged-with-bypass`.

## What it does not do

- It answers for approvals, not for CI. A pull request that weakens a check in a file no rule protects
  needs nobody, and the status is green. Protect the files your required checks are made of.
- It isn't posted on a merge queue's commits, so a repository with a merge queue can't require it yet.
