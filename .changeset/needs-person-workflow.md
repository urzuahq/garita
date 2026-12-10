---
default: patch
---

The repository runs `garita needs-person` in its own workflow, posting `garita/needs-person` on pull requests into `main` from a GitHub App whose key only the `garita-needs-person` environment holds, and re-judging after each review through a relay workflow. Each pull request is judged in its own job, one at a time per pull request, against `main`'s tip fetched just before judging. The same job writes the `--needs` report with the urzua `main` pins and `main`'s urzua config, with no token, no git-lfs and no hooks, and only the step that posts holds the App's token. It also re-judges every open pull request into `main` every 30 minutes, and a job that fails after minting its token posts a failure. Until RFC-11 open question 5 is confirmed (`GARITA_NEEDS_PERSON_OQ5_CONFIRMED`), a run started by a review posts only a failure.
