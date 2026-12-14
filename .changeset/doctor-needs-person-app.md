---
default: patch
---

`.garita/config.yaml`'s `doctor` section takes `needs_person_app`, a positive integer: the id of the GitHub App that posts `garita/needs-person` (RFC-11 §6), such as `doctor: { needs_person_app: 6220299 }`. With it set, `doctor/status-unpinned` (still a `warning`, whose level a config cannot set) reports a required `garita/needs-person` status pinned to any other App, to GitHub Actions or to none, and names the configured id and the one it found; a pin to that App passes. With it unset, any App but GitHub Actions still passes, and the warning that who posts the status is not fully verified now says `doctor` cannot tell which App should post it because `doctor.needs_person_app` is not set. Zero, a negative number, or anything that is not a whole number is a configuration error at `doctor.needs_person_app`.
