# System 1 observer (spike)

Runs a System 1 scorer in observe mode over every open pull request in every urzuahq repository
and logs what it would have decided. It blocks nothing: it only reads through `gh api` and never
comments on, labels or otherwise touches a pull request.

The scorer is any command that takes a unified diff on stdin plus `--title` and `--body`, prints
one JSON object in the shape garita's System 1 check reads (RFC-3 §4):

```json
{"score": 0.82, "decision": "hold", "threshold": 0.5, "provider": "...", "model": "...", "latency_ms": 41, "reasons": []}
```

and exits 0 whatever the score, 2 when it cannot score. The observer decides `pass` or `hold`
from its own `--threshold` (a score at or above it holds), not from the scorer's `decision`.

The default scorer, `stand_in_scorer.py`, is a fixed logistic over heuristic features of the
diff: CI, ownership, policy-config, build and security-sensitive paths; added lines that skip
failures, widen CI permissions or silence checks; removed tests, asserts and requirements; size;
docs-only and tests-only changes. Its weights are hand-set, not trained, because no trained
spike model is on `main`. It reports provider `spike-stand-in`, model `logistic-v0`. Swapping
in the judge means passing a different `--scorer` command; nothing else changes.

## Run once

```sh
. ~/.config/urzuahq-agents/env
cd spike/system-1-observer
python3 -I observe.py --once --render ~/.cache/garita-system1-observer/site
```

- `--once` lists non-archived repositories, then their open pull requests, and scores each head
  not already in the log. A run costs 1 call for the repository list, 1 per repository, and 2 per
  new head (diff, plus `.garita/config.yaml` at the base once per base). Repeat runs over unchanged
  heads cost only the listing calls.
- The log is JSONL at `~/.cache/garita-system1-observer/observations.jsonl` (`--log` to change).
  Each row: `repo`, `number`, `url`, `head`, `base`, `title`, `files`, `protected` (files matching
  the repository's `risk.protected` at the base, empty where it has no garita config), `score`,
  `decision` (`pass`, `hold` or `not-run`), `threshold`, `provider`, `model`, `latency_ms`,
  `reasons`, `scorer`, `scorer_exit`, `error` when not run, and `at`.
- A head is cached by repository, number, head SHA and scorer command, so changing `--scorer`
  scores every open head again. A scorer that exits non-zero, times out (`--timeout`, default
  120 s) or prints no readable score is logged as `not-run` and not retried for that head.
- `--render OUT_DIR` writes a static `OUT_DIR/index.html` from the latest row per pull request.

Other flags: `--org` (default `urzuahq`), `--gh PATH`, `--threshold` (default 0.5).

## Every 30 minutes as a systemd user timer

Not installed by this spike. Save these as `~/.config/systemd/user/garita-system1-observer.service`
and `~/.config/systemd/user/garita-system1-observer.timer`, with `CHECKOUT` replaced by the path to
a garita checkout:

```ini
[Unit]
Description=Observe-mode System 1 scorer over open urzuahq PRs

[Service]
Type=oneshot
WorkingDirectory=CHECKOUT/spike/system-1-observer
ExecStart=/bin/sh -c '. %h/.config/urzuahq-agents/env && exec python3 -I observe.py --once --render %h/.cache/garita-system1-observer/site'
Nice=10
```

```ini
[Unit]
Description=Run the System 1 observer every 30 minutes

[Timer]
OnBootSec=5min
OnUnitActiveSec=30min
Persistent=true

[Install]
WantedBy=timers.target
```

Then `systemctl --user daemon-reload && systemctl --user enable --now garita-system1-observer.timer`.
Logs: `journalctl --user -u garita-system1-observer`.

## Serve the page on the tailnet

```sh
devbox-serve static ~/.cache/garita-system1-observer/site <port> --purpose "System 1 observer: observe-mode scores over open urzuahq PRs" --ttl 7d
```

The timer rewrites `index.html` in place, so the served page stays current.

## Tests

```sh
python3 -I -m unittest discover -s spike/system-1-observer
```

They use a fake `gh` (`--gh`) and a fake scorer, and cover caching by head, a scorer exit 2
logged as `not-run`, protected-path matching and the rendered counts.
