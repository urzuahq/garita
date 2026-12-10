#!/usr/bin/env bash
# Usage: record-vitest.sh <vitest version>...
set -u

here=$(cd "$(dirname "$0")" && pwd -P)
out=$here/recordings
scratch=$(mktemp -d)
keep=0
trap '[ "$keep" = 1 ] || rm -rf "$scratch"' EXIT
scratch=$(cd "$scratch" && pwd -P)

export NO_COLOR=1
unset CI GITHUB_ACTIONS FORCE_COLOR
unset AI_AGENT AGENT CLAUDECODE CURSOR_AGENT CURSOR_TRACE_ID GEMINI_CLI CODEX_SANDBOX OPENCODE

sample() {
  local ws=$1 variants=$2
  mkdir -p "$ws/packages/app/src" "$ws/packages/lib/src" "$variants"
  echo '{"name":"sample","private":true,"type":"module"}' >"$ws/package.json"
  echo '{"name":"app","private":true,"type":"module"}' >"$ws/packages/app/package.json"
  echo '{"name":"lib","private":true,"type":"module"}' >"$ws/packages/lib/package.json"
  cat >"$ws/packages/app/src/math.test.ts" <<'TS'
import { describe, expect, it } from "vitest";

describe("math", () => {
  it("adds", () => {
    expect(1 + 1).toBe(2);
  });

  it("subtracts", () => {
    expect(3 - 1).toBe(1);
  });
});
TS
  cat >"$ws/packages/lib/src/ok.test.ts" <<'TS'
import { expect, test } from "vitest";

test("passes", () => {
  expect(true).toBe(true);
});
TS
  cat >"$variants/broken.test.ts" <<'TS'
import { test } from "vitest";

throw new Error("cannot load this module");

test("never runs", () => {});
TS
  cat >"$variants/noisy.test.ts" <<'TS'
import { expect, test } from "vitest";

test("logs", () => {
  console.log('{"looks": "like json"}');
  console.error("to stderr");
  expect(1).toBe(1);
});
TS
}

record() {
  local version=$1 ws=$scratch/vitest-$1 variants=$scratch/variants-$1
  local dir=$out/vitest@$version
  sample "$ws" "$variants"
  if ! (cd "$ws" && npm install --silent --ignore-scripts --no-audit --no-fund "vitest@$version" >/dev/null); then
    keep=1
    echo "npm install of vitest@$version failed; its workspace is kept in $ws" >&2
    exit 2
  fi
  local bin=$ws/node_modules/.bin/vitest
  rm -rf "$dir"

  rec() {
    local name=$1 cwd=$2
    shift 2
    local d=$dir/$name
    mkdir -p "$d"
    { echo "$cwd"; printf '%s\n' vitest "$@"; } >"$d/cmd"
    rm -rf "$ws/.vitest" "$ws"/packages/*/.vitest
    (cd "$ws/$cwd" && "$bin" "$@") >"$d/stdout" 2>"$d/stderr"
    echo $? >"$d/exit_code"
    local report
    report=$(sed -n 's/^JSON report written to //p' "$d/stdout" | tail -n1)
    if [ -n "$report" ] && [ -f "$report" ]; then
      cp "$report" "$d/report.json"
    fi
    local f
    for f in "$d"/*; do
      WS=$ws perl -pi -e 's/\Q$ENV{WS}\E/<WORKSPACE>/g' "$f"
    done
  }

  rec one-failing . run --reporter=json
  rec one-failing-in-package packages/app run --reporter=json
  rec one-failing-with-location . run --reporter=json --includeTaskLocation
  rec passing-in-package packages/lib run --reporter=json
  rec no-test-files . run --reporter=json no-such-test
  rec no-test-files-allowed . run --reporter=json --passWithNoTests no-such-test
  rec no-test-matched-name . run --reporter=json -t no-such-name
  rec output-file packages/app run --reporter=json --outputFile=report.json
  cp "$variants/broken.test.ts" "$ws/packages/lib/src/"
  rec import-error packages/lib run --reporter=json
  rm "$ws/packages/lib/src/broken.test.ts"
  cp "$variants/noisy.test.ts" "$ws/packages/lib/src/"
  rec console-output packages/lib run --reporter=json
  rm "$ws/packages/lib/src/noisy.test.ts"
  rec version . --version
}

for v in "$@"; do
  record "$v"
done
