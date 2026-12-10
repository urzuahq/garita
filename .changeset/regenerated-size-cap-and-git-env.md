---
default: minor
---

A `regenerated` check now stops as `not-run`, with a `regenerated/too-large` finding naming the file, when a committed blob or a file the generator writes under `paths` is over 100 MiB, instead of reading it whole. A `GIT_*` name in a `regenerated` check's `env` is now a configuration error, where it was dropped without a word. The `outside-paths` note compares each file outside `paths` with the length and SHA-256 kept from extracting the tree, so it no longer reads every blob from git a second time.
