#!/usr/bin/env bash
# Whether a change touches documentation alone, so pull-request CI may skip the
# Rust and macOS jobs. Prints `true` or `false`. Exit 2 when it cannot decide;
# the caller then runs everything.
#
# Every path counts: with --no-renames a rename is its old path deleted and its
# new path added, so moving docs/a.md to rust/a.md is not docs-only. An empty
# change is not docs-only. The change is <head> against its merge base with
# <base>, so commits that landed on <base> after the branch point do not count.
#
# usage: docs-only.sh <base> <head>
# exit:  0 a verdict on stdout; 2 bad invocation or unreadable history.
set -uo pipefail

[ "$#" -eq 2 ] || { echo "docs-only: usage: docs-only.sh <base> <head>" >&2; exit 2; }
base="$1"
head="$2"

for rev in "$base" "$head"; do
  git rev-parse --verify --quiet "$rev^{commit}" >/dev/null \
    || { echo "docs-only: $rev is not a commit" >&2; exit 2; }
done
mb="$(git merge-base "$base" "$head")" \
  || { echo "docs-only: $base and $head have no merge base" >&2; exit 2; }

# Only files no build, test, lint or contract step reads. Not docs/** whole:
# a Rust test reads docs/reference/config-template.yaml, and specs (*.tla,
# *.qnt) live under docs/. Not *.md at any depth: a crate's README can be a
# doctest through include_str!, and .github/, .urzua/ and .garita/ hold
# Markdown that tooling reads.
allowed() {
  case "$1" in
    docs/*.md | docs/assets/*.svg | docs/assets/*.png) return 0 ;;
    README.md) return 0 ;;
    .changeset/*.md) return 0 ;;
    *) return 1 ;;
  esac
}

list="$(mktemp)"
trap 'rm -f "$list"' EXIT
git -c core.quotePath=false diff -z --name-only --no-renames --no-ext-diff "$mb" "$head" -- >"$list" \
  || { echo "docs-only: cannot diff $mb..$head" >&2; exit 2; }

verdict=true
count=0
while IFS= read -r -d '' path; do
  count=$((count + 1))
  if allowed "$path"; then
    printf '  docs   %q\n' "$path" >&2
  else
    printf '  other  %q\n' "$path" >&2
    verdict=false
  fi
done <"$list"

if [ "$count" -eq 0 ]; then
  echo "docs-only: no changed paths" >&2
  verdict=false
fi
echo "$verdict"
