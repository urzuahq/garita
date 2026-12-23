---
Stable-Id: 01MAD9WH21XJ2ZMT8MNF7ZB777
Status: WontDo
Phase: 2
Track: rfc-13
Implements: RFC-13
Depends-on: MILE-15
---
# 17 — RFC-13 Phase 2: harden urzua's inputs before the record refusal lifts

## What

Harden the inputs garita hands urzua before RFC-13's in-session refusal of record paths (`garita/record-in-session`) lifts. Each gap is latent today, because Phase 1 refuses every path routed to urzua.

## Why

These came up in the independent review of #121 and become real once the refusal lifts.

## Done means

- **Config race (check-then-read).** A shell write can swap `.urzua/config.yaml` after garita compares it to the commit's blob (`pinned()` in `rust/crates/garita-io/src/engine/session_runner.rs`) and before urzua opens it. garita passes the blob itself to urzua (for example `--config=/dev/fd/N` from a pipe) or compares again after urzua exits, under a test that swaps the file.
- **More of urzua's inputs are pinned or isolated.** urzua's verdict also depends on the corpus in the work tree, git `HEAD`, `refs/urzua/pr/*` and the coming `.urzua/cache/*`. Each is pinned or isolated before the refusal lifts, tied to RFC-13 open question (a), urzua reading its config at a commit.
- **Record note.** RFC-13 §5 or RFC-2 §6 notes that #121 reads a tool's `status` word as the tool's own word (agent-cli-kit RFC-7 §5) and decides by exit code, `blocking` and findings.

> **Revision log**
>
> | Date | Change | Class |
> |---|---|---|
> | 2026-12-21 | Filed, `Status: Planned`, from issue #122. **Why:** decision 4455. | structural |
> | 2026-12-23 | `Status: WontDo`. **Why:** the first two items build what decision 1977 (2026-12-09) dropped: "drop the pins and race-window checks". Issue #122 is older than that decision, and moving it into this record carried it over unchecked. `pinned()` left the code in #144. A session that edits urzua's inputs is the optional hardened profile's concern (RFC-13), and the forge's review stays the boundary. The third item is done: RFC-13 §5 has the note. | structural |
