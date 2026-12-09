#!/usr/bin/env bash
# usage: scripts/conform-fixture.sh GARITA DIR
# Builds the repository the conformance runner runs in: DIR/repo, a git repository with a valid
# config and garita's hooks, where `garita doctor` passes; DIR/bin holds `garita`, which the caller
# puts on PATH. Exits 2 when doctor does not pass, so the runner never tests a not-run.
set -euo pipefail

if [ "$#" -ne 2 ]; then
  echo "conform-fixture.sh: usage: conform-fixture.sh GARITA DIR" >&2
  exit 2
fi
garita="$(realpath "$1")"
dir="$2"
if [ ! -x "$garita" ]; then
  echo "conform-fixture.sh: no garita binary at $garita; build it with cargo build first" >&2
  exit 2
fi

repo="$dir/repo"
mkdir -p "$repo/.garita" "$dir/bin"
ln -sf "$garita" "$dir/bin/garita"
export PATH="$dir/bin:$PATH"
git -C "$repo" init -q -b main
printf '.garita/receipts/\n' > "$repo/.gitignore"
printf 'schema_version: 1\nrisk:\n  classes: [{ name: routine }]\nchecks:\n  noop:\n    run: "true"\n    parser: exit-code\n    on: [commit, push, ci]\n' \
  > "$repo/.garita/config.yaml"
(cd "$repo" && garita hooks install > /dev/null)
if ! (cd "$repo" && garita doctor) | grep -q '"status":"pass"'; then
  echo "conform-fixture.sh: garita doctor does not pass in $repo, so the runner would test a not-run" >&2
  exit 2
fi
# The runner sends HEAD as the queries' base, so the fixture needs a commit there.
git -C "$repo" add -A
git -C "$repo" -c user.name=fixture -c user.email=fixture@example.invalid -c commit.gpgsign=false commit -q --no-verify -m fixture
