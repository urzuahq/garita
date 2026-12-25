#!/usr/bin/env bash
# Fails when garita's protected paths and CODEOWNERS drift apart: a path in
# `risk.protected` of the garita config with no CODEOWNERS line, or a
# CODEOWNERS line with no protected entry. garita's built-in protected set
# needs no entry in the config.
#
# It also fails when either file, or urzua's authority gates, drops a path on the
# floor below: the always-you list of decision 2607, which only a person may shrink
# (decision 3030 took rust/Cargo.toml and rust/Cargo.lock off it, decision 4104 took
# .github/workflows/** and .github/scripts/**, and decision 4167 kept the release workflows
# and this script). .garita/** is on it because that config decides what else needs a person
# (RFC-9 §2a).
#
# usage: protected-match.sh [config [codeowners [urzua]]]   (default: .garita/config.yaml .github/CODEOWNERS .urzua/config.yaml)
# exit:  0 when they match, 1 on drift, 2 when a file cannot be read or parsed.
set -uo pipefail

config="${1:-.garita/config.yaml}"
codeowners="${2:-.github/CODEOWNERS}"
urzua="${3:-.urzua/config.yaml}"
[ "$#" -le 3 ] || { echo "usage: protected-match.sh [config [codeowners [urzua]]]" >&2; exit 2; }
[ -r "$config" ] || { echo "protected-match: cannot read $config" >&2; exit 2; }
[ -r "$codeowners" ] || { echo "protected-match: cannot read $codeowners" >&2; exit 2; }
[ -r "$urzua" ] || { echo "protected-match: cannot read $urzua" >&2; exit 2; }

default_floor='.garita/**
.urzua/config.yaml
.github/workflows/prepare-release.yml
.github/workflows/publish-release.yml
.github/scripts/protected-match.sh
.github/release-paths
.github/CODEOWNERS
knope.toml
rust/crates/*/Cargo.toml
rust/rust-toolchain.toml
rust/rust-toolchain
rust/deny.toml
**/build.rs
.cargo/**
rust/.cargo/**
Makefile
GNUmakefile
makefile
scripts/install.sh
scripts/install-test.sh
scripts/contract-check.sh
scripts/conform-fixture.sh'
# The test harness swaps in its own floor; CI runs this with the default.
floor="${PROTECTED_MATCH_FLOOR-$default_floor}"
owner="${PROTECTED_MATCH_OWNER-@beauwilliams}"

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

# Only quoted entries on a `- paths:` line under `authority:` count, never a comment.
gate_paths=$(awk '
  /^[^[:space:]#]/ { in_auth = ($0 ~ /^authority:/) }
  in_auth && /^[[:space:]]*- paths:/ {
    line = $0
    sub(/#.*$/, "", line)
    while (match(line, /"[^"]*"/)) { print substr(line, RSTART + 1, RLENGTH - 2); line = substr(line, RSTART + RLENGTH) }
  }
' "$urzua")

# The last matching CODEOWNERS line wins, so every line must name only the floor's owner.
if [ -n "$floor" ]; then
  while IFS= read -r line; do
    set -f
    set -- $line
    set +f
    shift
    [ "$*" = "$owner" ] || { echo "protected-match: CODEOWNERS line \"$line\" names an owner other than $owner"; fail=1; }
  done < <(grep -vE '^[[:space:]]*(#|$)' "$codeowners")
fi

if [ -n "$floor" ]; then
  grep -qE "^[[:space:]]+maintainers:[[:space:]]*\{logins:[[:space:]]*\[${owner#@}\]\}[[:space:]]*$" "$urzua" \
    || { echo "protected-match: $urzua must name maintainers as {logins: [${owner#@}]} alone"; fail=1; }
  grep -qE '^[[:space:]]+- \{ name: protected, approvals: [1-9][0-9]* \}[[:space:]]*$' "$config" \
    || { echo "protected-match: $config must keep the protected class at one approval or more"; fail=1; }
  grep -qE '^[[:space:]]+(by: maintainers|- paths: .*by: maintainers)' "$urzua" \
    || { echo "protected-match: $urzua's path gate must be decided by maintainers"; fail=1; }
fi

while IFS= read -r p; do
  [ -n "$p" ] || continue
  grep -qxF -- "$p" <<<"$protected" || { echo "protected-match: $config drops $p from risk.protected, which is on the always-you floor"; fail=1; }
  u="${p%/\*\*}"
  grep -qxF -- "$u" <<<"$gate_paths" || { echo "protected-match: $urzua has no authority gate path \"$u\", which is on the always-you floor"; fail=1; }
done <<<"$floor"

[ "$fail" -eq 0 ] && echo "protected-match: $(grep -c . <<<"$protected") protected paths match CODEOWNERS"
exit "$fail"
