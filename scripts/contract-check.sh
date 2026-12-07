#!/usr/bin/env bash
set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
dir="$root/rust/crates/garita-core/tests/contract"
cd "$dir"

version=0.39.0
if command -v uvx >/dev/null 2>&1; then
  run=(uvx "check-jsonschema==$version")
elif command -v pipx >/dev/null 2>&1; then
  run=(pipx run --spec "check-jsonschema==$version" check-jsonschema)
else
  echo "contract-check.sh: neither uvx nor pipx is installed" >&2
  exit 2
fi

# macOS has shasum but no sha256sum; both print the same lines.
if command -v sha256sum >/dev/null 2>&1; then sha=(sha256sum); else sha=(shasum -a 256); fi

failed=0
total=0

# Checks one vendored directory: its schemas against its SHA256SUMS, and each example against the
# schema its name begins with. The schemas' $id is a name, not a location, so $refs resolve against
# the vendored copy.
check_dir() {
  local at="$1" label="$2"
  (
    cd "$at"
    shopt -s nullglob
    local examples=(examples/*.json) bad=0
    if [ ${#examples[@]} -eq 0 ]; then
      echo "FAIL  ${label:-.} holds no examples" >&2
      exit 1
    fi
    if ! "${sha[@]}" -- *.schema.json | diff - SHA256SUMS >&2; then
      echo "FAIL  ${label}SHA256SUMS does not match the vendored schemas" >&2
      bad=1
    fi
    local f name schema out
    for f in "${examples[@]}"; do
      name="$(basename "$f")"
      schema="${name%%.*}"
      if [ ! -f "$schema.schema.json" ]; then
        echo "FAIL  $label$f names no schema $schema.schema.json" >&2
        bad=1
      elif out="$("${run[@]}" --base-uri "file://$PWD/" --schemafile "$schema.schema.json" "$f" 2>&1)"; then
        echo "ok    $label$f"
      else
        echo "FAIL  $label$f should validate against $schema" >&2
        echo "$out" >&2
        bad=1
      fi
    done
    exit "$bad"
  ) || failed=1
  total=$((total + $(find "$at/examples" -maxdepth 1 -name '*.json' | wc -l)))
}

check_dir "$dir" ""
# agent-cli-kit RFC-7's draft schemas, outside the release VERSION pins, at the commit in drafts/COMMIT.
check_dir "$dir/drafts" drafts/

# The drafts carry the released schemas they $ref; those copies must be the vendored release's.
for f in "$dir"/drafts/*.schema.json; do
  name="$(basename "$f")"
  if [ -f "$dir/$name" ] && ! cmp -s "$f" "$dir/$name"; then
    echo "FAIL  drafts/$name differs from the vendored $name" >&2
    failed=1
  fi
done

if [ "$failed" -ne 0 ]; then
  exit 1
fi
echo "$total examples validate"
