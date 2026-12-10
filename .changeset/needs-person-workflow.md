---
default: patch
---

The repository runs `garita needs-person` in its own workflow, posting `garita/needs-person` on pull requests into `main` from a GitHub App whose key only the `garita-needs-person` environment holds, and re-judging after each review through a relay workflow. The same job writes the `--needs` report with the urzua `main` pins and `main`'s urzua config.
