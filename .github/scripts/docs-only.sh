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
# An allowed path is still not docs-only when its exact path string appears in
# a file under rust/, scripts/, .github/ or the Makefile at <base> (the target
# branch's tip, not the pull request's tree): a build or test step may read it.
# A grep that fails counts as a reference.
#
# usage: docs-only.sh <base> <head>
# exit:  0 a verdict on stdout; 2 bad invocation or unreadable history.
set -uo pipefail

[ "$#" -eq 2 ] || { echo "docs-only: usage: docs-only.sh <base> <head>" >&2; exit 2; }
base="$1"
head="$2"

for rev in "$base" "$head"; do
  # git would read a tag that holds the whole name when the ref itself is missing.
  case "$rev" in
    refs/*) git show-ref --verify --quiet "$rev" \
      || { echo "docs-only: $rev is not a ref" >&2; exit 2; } ;;
  esac
  git rev-parse --verify --quiet "$rev^{commit}" >/dev/null \
    || { echo "docs-only: $rev is not a commit" >&2; exit 2; }
done
mb="$(git merge-base --all "$base" "$head")" \
  || { echo "docs-only: $base and $head have no merge base" >&2; exit 2; }
# With several, a diff from any one of them can leave out what the others changed.
case "$mb" in *$'\n'*) echo "docs-only: $base and $head have several merge bases; merge $base into the branch" >&2; exit 2 ;; esac

# Kinds of file that are documentation. Not docs/** whole: specs (*.tla,
# *.qnt) and the config template live under docs/. Not *.md at any depth: a
# crate's README can be a doctest through include_str!, and .github/, .urzua/
# and .garita/ hold Markdown that tooling reads. Whether CI reads a given file
# is referenced()'s question.
allowed() {
  case "$1" in
    docs/*.md | docs/assets/*.svg | docs/assets/*.png) return 0 ;;
    README.md) return 0 ;;
    .changeset/*.md) return 0 ;;
    *) return 1 ;;
  esac
}

# Succeeds when <base> names the path in code CI runs, or when the grep fails.
referenced() {
  git grep -F -q -z -e "$1" "$base" -- rust scripts Makefile .github
  [ "$?" -ne 1 ]
}

list="$(mktemp)"
trap 'rm -f "$list"' EXIT
git -c core.quotePath=false diff -z --name-only --no-renames --no-ext-diff --ignore-submodules=none "$mb" "$head" -- >"$list" \
  || { echo "docs-only: cannot diff $mb..$head" >&2; exit 2; }

verdict=true
count=0
while IFS= read -r -d '' path; do
  count=$((count + 1))
  if ! allowed "$path"; then
    printf '  other  %q\n' "$path" >&2
    verdict=false
  elif referenced "$path"; then
    printf '  read   %q (named in code at %s)\n' "$path" "$base" >&2
    verdict=false
  else
    printf '  docs   %q\n' "$path" >&2
  fi
done <"$list"

if [ "$count" -eq 0 ]; then
  echo "docs-only: no changed paths" >&2
  verdict=false
fi
echo "$verdict"
