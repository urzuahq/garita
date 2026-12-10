#!/usr/bin/env bash
# Planted-violation coverage for release-invariants.sh each case
# asserted in both directions, so a guard that always passes fails this.
set -uo pipefail

guard="$(cd "$(dirname "$0")" && pwd)/release-invariants.sh"
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
fail=0

# Cases 1 and 2 must not depend on the repository's own workflows.
mkdir -p "$tmp/no-workflows"
versions() { "$guard" "$1" "$2" "$3" "$tmp/no-workflows"; }

expect() {
  local want="$1" desc="$2"; shift 2
  "$@" >/dev/null 2>&1
  local got=$?
  if [ "$got" -ne "$want" ]; then
    echo "  FAIL  $desc (want exit $want, got $got)"
    fail=1
  else
    echo "  ok    $desc"
  fi
}

manifest() { printf 'version = "%s"\n' "$1" > "$2"; }

# --- 1. manifest version against the newest tag, while fragments pend

fresh=$tmp/matching; mkdir -p "$fresh/.changeset"
printf -- '---\ndefault: patch\n---\n\nA fix.\n' > "$fresh/.changeset/a.md"
manifest "0.3.0" "$fresh/Cargo.toml"
expect 0 "manifest matches the newest tag with fragments pending" \
  versions "$fresh/.changeset" "$fresh/Cargo.toml" "v0.3.0"

leaked=$tmp/leaked; mkdir -p "$leaked/.changeset"
printf -- '---\ndefault: patch\n---\n\nA fix.\n' > "$leaked/.changeset/a.md"
manifest "0.4.0" "$leaked/Cargo.toml"
expect 1 "a release-prep bump ahead of its tag, with fragments pending" \
  versions "$leaked/.changeset" "$leaked/Cargo.toml" "v0.3.0"

inflight=$tmp/inflight; mkdir -p "$inflight/.changeset"
manifest "0.4.0" "$inflight/Cargo.toml"
expect 0 "the same bump is legitimate once the fragments are consumed" \
  versions "$inflight/.changeset" "$inflight/Cargo.toml" "v0.3.0"

notag=$tmp/notag; git init -q "$notag"; mkdir -p "$notag/.changeset"
printf -- '---\ndefault: patch\n---\n\nA fix.\n' > "$notag/.changeset/a.md"
manifest "0.1.0" "$notag/Cargo.toml"
expect 0 "no tags yet is nothing to compare against" \
  versions "$notag/.changeset" "$notag/Cargo.toml" ""

shallow=$tmp/shallow
git init -q "$shallow" && git -C "$shallow" -c user.name=t -c user.email=t@t commit -q --allow-empty -m a \
  && git -C "$shallow" -c user.name=t -c user.email=t@t commit -q --allow-empty -m b
git clone -q --depth 1 "file://$shallow" "$tmp/shallow-clone"
mkdir -p "$tmp/shallow-clone/.changeset"
printf -- '---\ndefault: patch\n---\n\nA fix.\n' > "$tmp/shallow-clone/.changeset/a.md"
manifest "0.1.0" "$tmp/shallow-clone/Cargo.toml"
expect 1 "a shallow checkout with no tags is not agreement" \
  versions "$tmp/shallow-clone/.changeset" "$tmp/shallow-clone/Cargo.toml" ""

# --- 2. a fragment's declared level against its own prose

major=$tmp/major; mkdir -p "$major/.changeset"
printf -- '---\ndefault: major\n---\n\n**Breaking: the config is now YAML.**\n' > "$major/.changeset/a.md"
manifest "0.3.0" "$major/Cargo.toml"
expect 0 "a breaking change declaring major" \
  versions "$major/.changeset" "$major/Cargo.toml" "v0.3.0"

mislevelled=$tmp/mislevelled; mkdir -p "$mislevelled/.changeset"
printf -- '---\ndefault: minor\n---\n\n**Breaking: the config is now YAML.**\n' > "$mislevelled/.changeset/a.md"
manifest "0.3.0" "$mislevelled/Cargo.toml"
expect 1 "a breaking change declaring minor ships as a patch pre-1.0" \
  versions "$mislevelled/.changeset" "$mislevelled/Cargo.toml" "v0.3.0"

nonbreaking=$tmp/nonbreaking; mkdir -p "$nonbreaking/.changeset"
printf -- '---\ndefault: patch\n---\n\nA fix that mentions nothing alarming.\n' > "$nonbreaking/.changeset/a.md"
manifest "0.3.0" "$nonbreaking/Cargo.toml"
expect 0 "an ordinary patch fragment" \
  versions "$nonbreaking/.changeset" "$nonbreaking/Cargo.toml" "v0.3.0"

# The level is read by key, not from a fixed line: another key may come first.
reordered=$tmp/reordered; mkdir -p "$reordered/.changeset"
printf -- '---\nextra: []\ndefault: minor\n---\n\n**Breaking: the config is now YAML.**\n' > "$reordered/.changeset/a.md"
manifest "0.3.0" "$reordered/Cargo.toml"
expect 1 "a breaking change declaring minor, with another key listed before default" \
  versions "$reordered/.changeset" "$reordered/Cargo.toml" "v0.3.0"

reordered_ok=$tmp/reordered_ok; mkdir -p "$reordered_ok/.changeset"
printf -- '---\nextra: []\ndefault: major\n---\n\n**Breaking: the config is now YAML.**\n' > "$reordered_ok/.changeset/a.md"
manifest "0.3.0" "$reordered_ok/Cargo.toml"
expect 0 "a breaking change declaring major, with another key listed before default" \
  versions "$reordered_ok/.changeset" "$reordered_ok/Cargo.toml" "v0.3.0"

# The guard fired on its own changeset, which described breaking changes
# without declaring one. A mention is not a declaration.
mention=$tmp/mention; mkdir -p "$mention/.changeset"
printf -- '---\ndefault: patch\n---\n\nChecks that a changeset describing a breaking change declares major.\n' > "$mention/.changeset/a.md"
manifest "0.3.0" "$mention/Cargo.toml"
expect 0 "prose about breaking changes is not a breaking change" \
  versions "$mention/.changeset" "$mention/Cargo.toml" "v0.3.0"

# --- 3. a workflow's git identity must belong to a GitHub account

identity() {
  local dir=$tmp/wf-$1; mkdir -p "$dir/.changeset" "$dir/wf"
  manifest "0.3.0" "$dir/Cargo.toml"
  printf '%s\n' "$2" > "$dir/wf/w.yml"
  WF_DIR=$dir
}
wf_guard() { "$guard" "$WF_DIR/.changeset" "$WF_DIR/Cargo.toml" "v0.3.0" "$WF_DIR/wf"; }

identity old '        run: |
          git config user.name "garita-release-bot"
          git config user.email "garita-release-bot@users.noreply.github.com"'
expect 1 "the unlinked release-bot identity" wf_guard

identity actions '        run: |
          git config user.name "github-actions[bot]"
          git config user.email "41898282+github-actions[bot]@users.noreply.github.com"'
expect 0 "the github-actions[bot] identity with its id" wf_guard

identity noid '        run: |
          git config user.name "release-app[bot]"
          git config user.email "release-app[bot]@users.noreply.github.com"'
expect 1 "a bot noreply address without the id prefix" wf_guard

identity human '        run: |
          git config user.name "Someone"
          git config user.email "someone@example.com"'
expect 1 "an arbitrary literal identity" wf_guard

identity nameonly '        run: git config user.name "release"'
expect 1 "a literal name that is not a bot account" wf_guard

identity runtime '      - id: app-token
        uses: actions/create-github-app-token@v3
      - run: |
          git -c user.name="${APP_SLUG}[bot]" \
            -c user.email="${APP_BOT_ID}+${APP_SLUG}[bot]@users.noreply.github.com" \
            commit --amend --no-edit
        env:
          APP_SLUG: ${{ steps.app-token.outputs.app-slug }}'
expect 0 "the run-time form built from the token action's app-slug" wf_guard

identity runtime_noslug '      - run: |
          git config user.name "${SLUG}[bot]"
          git config user.email "${ID}+${SLUG}[bot]@users.noreply.github.com"'
expect 1 "the run-time form in a workflow that never reads app-slug" wf_guard

identity runtime_noid '      - run: git config user.email "${SLUG}[bot]@users.noreply.github.com"
        env:
          SLUG: ${{ steps.app-token.outputs.app-slug }}'
expect 1 "the run-time form without the id prefix" wf_guard

identity none '      - run: echo no identity here'
expect 0 "a workflow that sets no identity" wf_guard

repo_wf=$(cd "$(dirname "$guard")/../workflows" && pwd)
expect 0 "this repository's own workflows" \
  "$guard" "$fresh/.changeset" "$fresh/Cargo.toml" "v0.3.0" "$repo_wf"

if [ "$fail" -eq 0 ]; then
  echo "release-invariants: all cases passed"
else
  echo "release-invariants: FAILURES"
fi
exit "$fail"
