#!/usr/bin/env bash
# Planted cases for docs-only.sh: each builds a repository with a base and a
# head commit and asserts the verdict, so a classifier that always says `true`
# (or always `false`) fails this.
set -uo pipefail

classify="$(cd "$(dirname "$0")" && pwd)/docs-only.sh"
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
fail=0
n=0

# Git never looks above the sandbox, so a broken case cannot touch the
# repository this runs in.
export GIT_CEILING_DIRECTORIES="$tmp"
unset GIT_DIR GIT_WORK_TREE GIT_INDEX_FILE
cd "$tmp" || exit 2

g() { git -c user.name=t -c user.email=t@t -c commit.gpgsign=false -c init.defaultBranch=main "$@" >/dev/null 2>&1; }

# Sets r to a fresh repository with a docs file, a Rust file and a workflow on
# `main`, checked out on a `pr` branch at the same commit.
fresh() {
  n=$((n + 1))
  r="$tmp/r$n"
  mkdir -p "$r/docs/rfc" "$r/rust/src" "$r/.github/workflows"
  printf 'rfc\n' >"$r/docs/rfc/a.md"
  printf 'fn main() {}\n' >"$r/rust/src/main.rs"
  printf 'name: ci\n' >"$r/.github/workflows/ci.yml"
  (cd "$r" && g init -q && g add -A && g commit -qm base && g checkout -q -b pr) \
    || { echo "  FAIL  cannot build fixture $r"; exit 1; }
}

commit() { (cd "$1" && g add -A && g commit -qm change --allow-empty); }

expect() { # want description repo [base head]
  local want="$1" desc="$2" r="$3" got
  got=$(cd "$r" && "$classify" "${4:-main}" "${5:-pr}" 2>/dev/null)
  local code=$?
  [ "$code" -eq 0 ] || got="exit $code"
  if [ "$got" != "$want" ]; then
    echo "  FAIL  $desc (want $want, got $got)"
    fail=1
  else
    echo "  ok    $desc"
  fi
}

fresh; printf 'more\n' >>"$r/docs/rfc/a.md"; commit "$r"
expect true "an edited RFC" "$r"

fresh; mkdir -p "$r/.changeset"; printf 'x\n' >"$r/README.md"; printf -- '---\ndefault: patch\n---\n' >"$r/.changeset/x.md"
commit "$r"
expect true "the README and a changeset fragment" "$r"

fresh; mkdir -p "$r/docs/assets"; printf '<svg/>\n' >"$r/docs/assets/l.svg"; commit "$r"
expect true "a docs image" "$r"

fresh; (cd "$r" && g rm -q docs/rfc/a.md); commit "$r"
expect true "a deleted docs file" "$r"

fresh; (cd "$r" && g mv docs/rfc/a.md docs/b.md); commit "$r"
expect true "a rename within docs" "$r"

fresh; (cd "$r" && g checkout -q main && printf 'fn x() {}\n' >>rust/src/main.rs && g commit -qam base-moved && g checkout -q pr)
printf 'more\n' >>"$r/docs/rfc/a.md"; commit "$r"
expect true "a docs change on a branch whose base later changed Rust" "$r"

fresh; printf 'more\n' >>"$r/docs/rfc/a.md"; printf 'fn y() {}\n' >>"$r/rust/src/main.rs"; commit "$r"
expect false "docs and Rust together" "$r"

fresh; mkdir -p "$r/rust/doc"; (cd "$r" && g mv docs/rfc/a.md rust/doc/a.md); commit "$r"
expect false "a rename from docs/ into rust/" "$r"

fresh; (cd "$r" && g mv rust/src/main.rs docs/main.md); commit "$r"
expect false "a rename from rust/ into docs/" "$r"

fresh; (cd "$r" && g rm -q rust/src/main.rs); commit "$r"
expect false "a deleted Rust file" "$r"

# A repository can tell git to leave a submodule out of its diffs.
fresh
sub() { (cd "$r" && g update-index --add --cacheinfo "160000,$1,vendor/x"); }
printf '[submodule "vendor/x"]\n\tpath = vendor/x\n\turl = ./x\n\tignore = all\n' >"$r/.gitmodules"
(cd "$r" && g checkout -q main && g add .gitmodules)
sub 1111111111111111111111111111111111111111
(cd "$r" && g commit -qm submodule && g checkout -q -B pr)
printf 'more\n' >>"$r/docs/rfc/a.md"
(cd "$r" && g add docs)
sub 2222222222222222222222222222222222222222
(cd "$r" && g commit -qm change)
expect false "docs and a bumped submodule whose changes .gitmodules hides" "$r"

fresh; printf 'on: push\n' >>"$r/.github/workflows/ci.yml"; commit "$r"
expect false "a workflow change" "$r"

fresh; printf 'x\n' >"$r/.github/PULL_REQUEST_TEMPLATE.md"; commit "$r"
expect false "Markdown under .github/" "$r"

fresh; mkdir -p "$r/.urzua/templates"; printf 'x\n' >"$r/.urzua/templates/bug.md"; commit "$r"
expect false "Markdown under .urzua/" "$r"

fresh; mkdir -p "$r/.garita"; printf 'x\n' >"$r/.garita/config.yaml"; commit "$r"
expect false "the garita policy" "$r"

fresh; mkdir -p "$r/rust/crates/c"; printf 'x\n' >"$r/rust/crates/c/README.md"; commit "$r"
expect false "a crate README a doctest can include" "$r"

fresh; mkdir -p "$r/docs/reference"; printf 'x: 1\n' >"$r/docs/reference/config-template.yaml"; commit "$r"
expect false "the config template a Rust test reads" "$r"

fresh; mkdir -p "$r/docs/model"; printf 'x\n' >"$r/docs/model/Gate.tla"; commit "$r"
expect false "a spec under docs/" "$r"

fresh; printf 'x\n' >"$r/CHANGELOG.md"; commit "$r"
expect false "the changelog" "$r"

fresh; printf 'x\n' >"$r/Makefile"; printf 'x\n' >"$r/knope.toml"; commit "$r"
expect false "the Makefile and knope.toml" "$r"

fresh; mkdir -p "$r/scripts"; printf 'x\n' >"$r/scripts/install.sh"; commit "$r"
expect false "a script" "$r"

fresh; printf 'x\n' >"$r/docs/rfc/x.md.rs"; commit "$r"
expect false "a docs path that only contains .md" "$r"

fresh; mkdir -p "$r/rust/a"$'\n'"docs"; printf 'x\n' >"$r/rust/a"$'\n'"docs/b.md"; commit "$r"
expect false "a Rust path whose name holds a newline and a docs path" "$r"

fresh; commit "$r"
expect false "an empty change" "$r"

fresh; printf 'read("docs/rfc/RFC-9-x.md")\n' >"$r/rust/src/t.rs"; printf 'x\n' >"$r/docs/rfc/RFC-9-x.md"
commit "$r"; (cd "$r" && g checkout -q main && g merge -q --ff-only pr && g checkout -q pr)
printf 'more\n' >>"$r/docs/rfc/RFC-9-x.md"; commit "$r"
expect false "an RFC a Rust test reads" "$r"

fresh; printf 'read("docs/rfc/RFC-9-x.md")\n' >"$r/rust/src/t.rs"; printf 'x\n' >"$r/docs/rfc/RFC-9-x.md"
commit "$r"; (cd "$r" && g checkout -q main && g merge -q --ff-only pr && g checkout -q pr)
printf 'more\n' >>"$r/docs/rfc/a.md"; commit "$r"
expect true "an RFC nothing reads, beside one a Rust test reads" "$r"

fresh; printf 'x\n' >"$r/docs/rfc/b.md"; commit "$r"
(cd "$r" && g checkout -q main && g merge -q --ff-only pr && g checkout -q -B pr main && g checkout -q main && printf 'read("docs/rfc/b.md")\n' >rust/src/t.rs \
  && g add -A && g commit -qm reader && g checkout -q pr)
printf 'more\n' >>"$r/docs/rfc/b.md"; commit "$r"
expect false "a reference on the target's tip that the head and merge base lack" "$r"

fresh; printf 'more\n' >>"$r/docs/rfc/a.md"; commit "$r"
mkdir -p "$tmp/shim"
printf '#!/usr/bin/env bash\n[ "$1" = grep ] && exit 128\nexec %q "$@"\n' "$(command -v git)" >"$tmp/shim/git"
chmod +x "$tmp/shim/git"
got=$(cd "$r" && PATH="$tmp/shim:$PATH" "$classify" main pr 2>/dev/null); code=$?
if [ "$code" -ne 0 ] || [ "$got" != false ]; then
  echo "  FAIL  a failing grep (want false, got ${got:-exit $code})"; fail=1
else
  echo "  ok    a failing grep"
fi

fresh; (cd "$r" && g checkout -q --orphan lone && printf 'x\n' >docs/rfc/a.md && g add -A && g commit -qm lone)
expect "exit 2" "no merge base" "$r" main lone

fresh; printf 'b\n' >"$r/docs/rfc/b.md"; commit "$r"
(cd "$r" && g checkout -q main && printf 'c\n' >docs/rfc/c.md && g add -A && g commit -qm main && g tag m \
  && g merge -q --no-ff -m x pr && g checkout -q pr && g merge -q --no-ff -m y m)
expect "exit 2" "several merge bases" "$r"

fresh; printf 'more\n' >>"$r/docs/rfc/a.md"; commit "$r"
(cd "$r" && g update-ref refs/tags/refs/remotes/origin/main main)
expect "exit 2" "a tag named as the full ref that is missing" "$r" refs/remotes/origin/main

fresh
expect "exit 2" "a base that is not a commit" "$r" nope pr
expect "exit 2" "a head that is not a commit" "$r" main nope

got=$(cd "$r" && "$classify" main 2>/dev/null); code=$?
if [ "$code" -ne 2 ]; then echo "  FAIL  one argument (want exit 2, got $code)"; fail=1; else echo "  ok    one argument"; fi

if [ "$fail" -eq 0 ]; then echo "docs-only: all cases passed"; else echo "docs-only: FAILURES"; fi
exit "$fail"
