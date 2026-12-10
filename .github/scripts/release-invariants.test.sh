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
          APP_BOT_ID=$(gh api "/users/${APP_SLUG}%5Bbot%5D" --jq .id)
          git -c user.name="${APP_SLUG}[bot]" \
            -c user.email="${APP_BOT_ID}+${APP_SLUG}[bot]@users.noreply.github.com" \
            commit --amend --no-edit
        env:
          APP_SLUG: ${{ steps.app-token.outputs.app-slug }}'
expect 0 "the run-time form built from the token action's app-slug and a looked-up id" wf_guard

identity runtime_echo '      - run: |
          echo "${{ steps.app-token.outputs.app-slug }}"
          git -c user.name="${Y}[bot]" \
            -c user.email="${X}+${Y}[bot]@users.noreply.github.com" \
            commit --amend --no-edit'
expect 1 "the run-time form with arbitrary variables in a workflow that only echoes app-slug" wf_guard

identity runtime_noid_lookup '      - id: app-token
        uses: actions/create-github-app-token@v3
      - run: |
          git -c user.email="${X}+${APP_SLUG}[bot]@users.noreply.github.com" commit --amend --no-edit
        env:
          APP_SLUG: ${{ steps.app-token.outputs.app-slug }}'
expect 1 "the run-time form with an id that no gh api lookup assigned" wf_guard

identity runtime_foreign_slug '      - id: app-token
        uses: actions/create-github-app-token@v3
      - run: |
          APP_BOT_ID=$(gh api "/users/${APP_SLUG}%5Bbot%5D" --jq .id)
          git -c user.email="${APP_BOT_ID}+${OTHER}[bot]@users.noreply.github.com" commit --amend --no-edit
        env:
          APP_SLUG: ${{ steps.app-token.outputs.app-slug }}'
expect 1 "the run-time form with a slug that is not the token action's output" wf_guard

identity comment_trailing '        run: |
          git config user.email "bad@example.com" # temp'
expect 1 "a bad email followed by a trailing comment" wf_guard

identity comment_hash_arg '        run: |
          git config user.email "bad@example.com" && echo "#1"'
expect 1 "a bad email followed by a quoted # argument" wf_guard

identity comment_line '        run: |
          # git config user.email "bad@example.com"'
expect 0 "an indented comment line is not a git identity" wf_guard

identity multikey_bad_email '        run: |
          git -c user.email=bad@example.com -c user.name="x[bot]" \
            commit --amend --no-edit'
expect 1 "a bad email before a good name on one line" wf_guard

identity multikey_bad_name '        run: |
          git -c user.name="Someone" -c user.email=41898282+github-actions[bot]@users.noreply.github.com \
            commit --amend --no-edit'
expect 1 "a bad name before a good email on one line" wf_guard

identity multikey_ok '        run: |
          git -c user.email=41898282+github-actions[bot]@users.noreply.github.com -c user.name="github-actions[bot]" \
            commit --amend --no-edit'
expect 0 "a good email and name on one line" wf_guard

identity quoted_key '        run: |
          git -c "user.email=41898282+github-actions[bot]@users.noreply.github.com" commit --amend --no-edit'
expect 0 "a good email with the quote before the key" wf_guard

identity quoted_key_bad '        run: |
          git -c "user.email=bad@example.com" commit --amend --no-edit'
expect 1 "a bad email with the quote before the key" wf_guard

identity author_bad '        run: git commit --author="Someone <someone@example.com>" -m x'
expect 1 "--author with a human identity" wf_guard
identity author_ok '        run: git commit --author="github-actions[bot] <41898282+github-actions[bot]@users.noreply.github.com>" -m x'
expect 0 "--author with the linked bot identity" wf_guard

identity env_author_bad '        env:
          GIT_AUTHOR_NAME: Someone
          GIT_AUTHOR_EMAIL: bad@example.com'
expect 1 "GIT_AUTHOR_* in an env map with bad values" wf_guard
identity env_author_ok '        env:
          GIT_AUTHOR_NAME: github-actions[bot]
          GIT_AUTHOR_EMAIL: 41898282+github-actions[bot]@users.noreply.github.com'
expect 0 "GIT_AUTHOR_* in an env map with the linked bot identity" wf_guard

identity env_committer_bad '        env:
          GIT_COMMITTER_EMAIL: bad@example.com'
expect 1 "GIT_COMMITTER_EMAIL in an env map with a bad value" wf_guard
identity env_committer_ok '        env:
          GIT_COMMITTER_NAME: "github-actions[bot]"
          GIT_COMMITTER_EMAIL: "41898282+github-actions[bot]@users.noreply.github.com"'
expect 0 "GIT_COMMITTER_* in an env map with the linked bot identity" wf_guard

identity inline_env_bad '        run: GIT_COMMITTER_EMAIL=bad@example.com GIT_COMMITTER_NAME="github-actions[bot]" git commit -m x'
expect 1 "GIT_COMMITTER_* set inline with a bad email" wf_guard
identity inline_env_ok '        run: GIT_AUTHOR_NAME="github-actions[bot]" GIT_AUTHOR_EMAIL=41898282+github-actions[bot]@users.noreply.github.com git commit -m x'
expect 0 "GIT_AUTHOR_* set inline with the linked bot identity" wf_guard

identity input_email_bad '      - uses: some/commit-action@v1
        with:
          git-user-email: bad@example.com'
expect 1 "a git-user-email action input with a bad value" wf_guard
identity input_email_ok '      - uses: some/commit-action@v1
        with:
          git-user-name: github-actions[bot]
          git-user-email: 41898282+github-actions[bot]@users.noreply.github.com'
expect 0 "git-user-name and git-user-email action inputs with the linked bot identity" wf_guard

identity input_name_bad '      - uses: some/commit-action@v1
        with:
          git-user-name: Someone'
expect 1 "a git-user-name action input with a bad value" wf_guard

identity input_author_bad '      - uses: some/pr-action@v1
        with:
          author: Someone <someone@example.com>'
expect 1 "an author action input with a human identity" wf_guard
identity input_author_ok '      - uses: some/pr-action@v1
        with:
          author: "github-actions[bot] <41898282+github-actions[bot]@users.noreply.github.com>"'
expect 0 "an author action input with the linked bot identity" wf_guard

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
