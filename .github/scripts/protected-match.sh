#!/usr/bin/env bash
# Fails when garita's protected paths and CODEOWNERS drift apart: a path in
# `risk.protected` of the garita config with no CODEOWNERS line, or a
# CODEOWNERS line with no protected entry. garita's built-in protected set
# needs no entry in the config.
#
# usage: protected-match.sh [config [codeowners]]   (default: .garita/config.yaml .github/CODEOWNERS)
# exit:  0 when they match, 1 on drift, 2 when a file cannot be read or parsed.
set -uo pipefail

config="${1:-.garita/config.yaml}"
codeowners="${2:-.github/CODEOWNERS}"
[ "$#" -le 2 ] || { echo "usage: protected-match.sh [config [codeowners]]" >&2; exit 2; }
[ -r "$config" ] || { echo "protected-match: cannot read $config" >&2; exit 2; }
[ -r "$codeowners" ] || { echo "protected-match: cannot read $codeowners" >&2; exit 2; }

builtin='.garita/**
.github/workflows/**
**/*.[tT][lL][aA]
**/*.[qQ][nN][tT]
**/*.tla
**/*.TLA
**/*.qnt
**/*.QNT'

# Block-style `risk.protected` only; any other shape is a parse error, not an empty list.
protected=$(awk '
  function indent(s) { match(s, /^ */); return RLENGTH }
  /^[[:space:]]*(#|$)/ { next }
  in_risk && indent($0) == 0 { in_risk = 0 }
  /^risk:[[:space:]]*$/ { in_risk = 1; next }
  in_list {
    if (indent($0) > list_indent && $0 ~ /^[[:space:]]*- /) {
      v = $0
      sub(/^[[:space:]]*- [[:space:]]*/, "", v)
      sub(/[[:space:]]+#.*$/, "", v)
      sub(/[[:space:]]+$/, "", v)
      if (v ~ /^".*"$/ || v ~ /^\x27.*\x27$/) v = substr(v, 2, length(v) - 2)
      print v
      next
    }
    if (indent($0) <= list_indent) { in_list = 0; done = 1 }
    else { bad = 1; exit }
  }
  in_risk && $0 ~ /^[[:space:]]+protected:/ {
    if ($0 !~ /^[[:space:]]+protected:[[:space:]]*$/) { bad = 1; exit }
    list_indent = indent($0); in_list = 1; found = 1
  }
  END { if (bad || !found) exit 2 }
' "$config") || { echo "protected-match: no block-style risk.protected list in $config" >&2; exit 2; }

# A CODEOWNERS pattern in the config's form: `/x/` is `x/**`, `/x` is `x`, and a
# pattern with no inner slash matches at any depth.
owned=$(awk '
  /^[[:space:]]*(#|$)/ { next }
  NF < 2 { print "UNOWNED " $1; next }
  {
    p = $1
    if (p ~ /^\//) p = substr(p, 2)
    else if (p !~ /\// || p ~ /^[^\/]+\/$/) { if (p !~ /^\*\*\//) p = "**/" p }
    if (p ~ /\/$/) p = p "**"
    print p
  }
' "$codeowners")

fail=0
while IFS= read -r line; do
  case "$line" in
    "UNOWNED "*) echo "protected-match: CODEOWNERS line ${line#UNOWNED } names no owner"; fail=1 ;;
  esac
done <<<"$owned"

while IFS= read -r p; do
  [ -n "$p" ] || continue
  grep -qxF -- "$p" <<<"$owned" || { echo "protected-match: protected path $p has no CODEOWNERS line"; fail=1; }
done <<<"$protected"

while IFS= read -r p; do
  case "$p" in "UNOWNED "*|"") continue ;; esac
  grep -qxF -- "$p" <<<"$protected" && continue
  grep -qxF -- "$p" <<<"$builtin" && continue
  echo "protected-match: CODEOWNERS pattern $p has no protected entry in $config"
  fail=1
done <<<"$owned"

[ "$fail" -eq 0 ] && echo "protected-match: $(grep -c . <<<"$protected") protected paths match CODEOWNERS"
exit "$fail"
