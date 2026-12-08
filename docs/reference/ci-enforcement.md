# garita in garita's CI

Every pull request, merge queue entry and push to `main` runs `garita run --trigger ci` on the
change. The `garita` job in [`.github/workflows/ci.yml`](../../.github/workflows/ci.yml) does it, and
the required `ci` check fails unless that job succeeds.

- **A released binary.** The job installs a published release, never the binary the change builds,
  so a change cannot loosen the gate that judges it. It runs the target branch's copy of
  [`scripts/install.sh`](../../scripts/install.sh), which checks the archive's sha256 and its build
  provenance attestation before installing it.
- **The base.** A pull request is measured against `origin/<target branch>`, a merge queue entry
  against the queue's base commit, and a push against the commit before it. A push with no previous
  commit skips the run with a notice.
- **The result.** The job's result is garita's exit code: 0 passes, 1 (`fail`) and 2 (`not-run`)
  fail it. The JSON report is uploaded as the `garita-report` artifact, and a summary is printed in
  the log.
- **Every change.** The job runs on docs-only pull requests too, since risk classes and protected
  paths cover documentation.

## Bump the pinned release

The version and the sha256 of its `x86_64-unknown-linux-gnu` archive are `GARITA_PIN_VERSION` and
`GARITA_PIN_SHA256` at the top of the `garita` job. Compute the sha256 from the release:

```sh
gh release download "$tag" --repo urzuahq/garita --pattern 'garita-x86_64-unknown-linux-gnu.tar.gz'
sha256sum garita-x86_64-unknown-linux-gnu.tar.gz
```

Change both values in one pull request. `.github/**` is protected, so the bump needs a person's
approval.
