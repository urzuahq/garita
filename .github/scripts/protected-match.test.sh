#!/usr/bin/env bash
# Planted cases for protected-match.sh: each writes a config and a CODEOWNERS
# file and asserts the exit code, so a check that always passes (or always
# fails) fails this.
set -uo pipefail

check="$(cd "$(dirname "$0")" && pwd)/protected-match.sh"
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
fail=0
n=0
u="$tmp/urzua.yaml"
printf '%s\n' 'authority:' '  deciders:' '    maintainers: {logins: [maintainer]}' '  gates:' '    - paths: ["Makefile", ".github"]  # "rust/Cargo.lock"' '      by: maintainers' >"$u"
export PROTECTED_MATCH_FLOOR="" PROTECTED_MATCH_OWNER="@maintainer"

# Sets c and o to a fresh config and CODEOWNERS pair that match.
fresh() {
  n=$((n + 1))
  c="$tmp/config$n.yaml"
  o="$tmp/CODEOWNERS$n"
  cat >"$c" <<'EOF'
schema_version: 1
risk:
  classes:
    - { name: standard, approvals: 0 }
    - { name: protected, approvals: 1 }
  protected:
    - ".github/**"
    - "rust/Cargo.lock"
    - '**/build.rs'
    - Makefile  # a comment
  match:
    - { paths: ["rust/**"], class: standard }
checks: {}
EOF
  cat >"$o" <<'EOF'
# owners
/.github/          @maintainer
/.garita/          @maintainer
/rust/Cargo.lock   @maintainer

**/build.rs        @maintainer
/Makefile          @maintainer
*.tla              @maintainer
*.QNT              @maintainer
EOF
}

expect() { # want description [extra args]
  local want="$1" desc="$2" got
  "$check" "$c" "$o" "$u" >/dev/null 2>&1
  got=$?
  if [ "$got" -ne "$want" ]; then
    echo "  FAIL  $desc (want exit $want, got $got)"
    fail=1
  else
    echo "  ok    $desc"
  fi
}

fresh
expect 0 "a matching pair, built-in paths owned without an entry"

fresh; sed -i '/Cargo.lock/d' "$o"
expect 1 "a protected file with no CODEOWNERS line"

fresh; sed -i '/build.rs/d' "$o"
expect 1 "a protected glob with no CODEOWNERS line"

fresh; sed -i '\|^/.github/|d' "$o"
expect 1 "a protected directory with no CODEOWNERS line"

fresh; printf '/rust/deny.toml    @maintainer\n' >>"$o"
expect 1 "a CODEOWNERS line with no protected entry"

fresh; printf '/docs/             @maintainer\n' >>"$o"
expect 1 "a CODEOWNERS directory with no protected entry"

fresh; sed -i 's|^/Makefile .*|/Makefile|' "$o"
expect 1 "a CODEOWNERS line that names no owner"

fresh; sed -i 's|^/rust/Cargo.lock|/rust/Cargo.toml|' "$o"
expect 1 "a CODEOWNERS line for a sibling file"

fresh; sed -i 's|^/rust/Cargo.lock|rust/Cargo.lock/|' "$o"
expect 1 "a CODEOWNERS directory where the config names a file"

fresh; sed -i 's|^/Makefile|Makefile|' "$o"
expect 1 "an unanchored CODEOWNERS line for an anchored path"

fresh; sed -i 's|    - Makefile  # a comment|    - "Makefile"|' "$c"
expect 0 "quoted and unquoted entries read the same"

fresh; sed -i 's|^  protected:$|  protected: [".github/**"]|; /^    - /d' "$c"
expect 2 "a flow-style protected list is refused, not read as empty"

fresh; sed -i '/^  protected:$/,/Makefile/d' "$c"
expect 2 "a config with no protected list"

fresh; c="$tmp/missing.yaml"
expect 2 "a config that cannot be read"

fresh; PROTECTED_MATCH_FLOOR="Makefile"
expect 0 "a floor path in the config and urzua's gates"
fresh; PROTECTED_MATCH_FLOOR="Makefile"; sed -i '/Makefile/d' "$c" "$o"
expect 1 "a floor path dropped from both the config and CODEOWNERS"
fresh; PROTECTED_MATCH_FLOOR="rust/Cargo.lock"
expect 1 "a floor path missing from urzua's gates"
fresh; PROTECTED_MATCH_FLOOR=".github/**"
expect 0 "a floor directory matches its urzua gate path without /**"
fresh; PROTECTED_MATCH_FLOOR="Makefile"; echo "/Makefile  @someone-else" >>"$o"
expect 1 "a later CODEOWNERS line hands a floor path to another owner"
fresh; PROTECTED_MATCH_FLOOR="Makefile"; sed -i 's/approvals: 1/approvals: 0/' "$c"
expect 1 "the protected class lowered to no approvals"
fresh; PROTECTED_MATCH_FLOOR="Makefile"; u2="$u"; u="$tmp/urzua-other.yaml"; sed 's/logins: \[maintainer\]/logins: [maintainer, a-bot]/' "$u2" >"$u"
expect 1 "another login added to the maintainers"
u="$u2"
PROTECTED_MATCH_FLOOR=""

if [ "$fail" -eq 0 ]; then echo "protected-match: all cases passed"; else echo "protected-match: FAILURES"; fi
exit "$fail"
