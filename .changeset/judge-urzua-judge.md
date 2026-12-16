---
default: major
---

A change in behaviour, so a `major` changeset, which below 1.0 releases the next minor version: with urzua 0.4.28 or later, `garita judge` can now refuse edits it allowed before.

`garita judge` reaches urzua through `urzua judge` (MILE-15). With an urzua at 0.4.28 or later whose `describe` lists `judge`, the urzua session check runs once with every path that is its own, sending an RFC-7 judge query whose `base` is the full commit of the fetched target ref, so urzua reads its configuration and authority table there and a gate removed in the work tree still applies. urzua's `verdict.kind` is read with its exit code: `allow` at exit 0 allows unless a finding refuses (a decider finding still refuses); `refuse` passes each of urzua's `reasons` through as a cause `urzua/<rule>`; `ask` is `refuse` in this version, with each `why` entry as a cause. A readable `refuse` or `ask` after exit 0 still refuses; `allow` or an unreadable report after exit 1 is `check-unreadable` and refuses. Exit 2, or an unreadable, unknown-kind or unknown-contract report after exit 0, is a warning that decides nothing and keeps `garita/record-in-session`. An older urzua, or one that lists no `judge`, runs `urzua check --stdin-path` per path as before.
