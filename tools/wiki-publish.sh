#!/usr/bin/env bash
# Publishes docs/wiki/ to the GitHub wiki (FRaccie/ember-games-launcher.wiki, branch master).
# The wiki becomes an exact copy of docs/wiki/: pages at its root, images/ kept, pages removed here removed there.
# It commits only when something changed, so running it twice does nothing the second time.
# Screenshots are not made in CI: they are regenerated locally from the UI in app/ui and committed with the pages.
#
#   tools/wiki-publish.sh            publish
#   tools/wiki-publish.sh --dry-run  show what would change, push nothing
#
# Auth: anonymous for reading. To push it uses GITHUB_TOKEN (or GH_TOKEN) from the environment if set,
# otherwise your own git credentials. The token never goes on a command line or into a file.
set -euo pipefail

dry_run=false
case "${1:-}" in
  "") ;;
  --dry-run) dry_run=true ;;
  *) echo "usage: $0 [--dry-run]" >&2; exit 2 ;;
esac

repo_root=$(git -C "$(dirname "$0")" rev-parse --show-toplevel)
src="$repo_root/docs/wiki"
wiki_url="${WIKI_URL:-https://github.com/FRaccie/ember-games-launcher.wiki.git}"
wiki_branch="${WIKI_BRANCH:-master}"
sha=$(git -C "$repo_root" rev-parse --short HEAD)

[ -f "$src/Home.md" ] || { echo "error: $src/Home.md not found" >&2; exit 1; }

token="${GITHUB_TOKEN:-${GH_TOKEN:-}}"
if [ -n "$token" ]; then
  # Passed through git's environment config, so it is not visible in the process list.
  export GIT_CONFIG_COUNT=1
  export GIT_CONFIG_KEY_0="http.https://github.com/.extraheader"
  GIT_CONFIG_VALUE_0="Authorization: basic $(printf 'x-access-token:%s' "$token" | base64 -w0)"
  export GIT_CONFIG_VALUE_0
  # Actions hides the raw token in logs, not this encoded form.
  if [ -n "${GITHUB_ACTIONS:-}" ]; then echo "::add-mask::${GIT_CONFIG_VALUE_0#*basic }"; fi
fi

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

git clone --quiet --depth 1 --branch "$wiki_branch" "$wiki_url" "$work/wiki"
cd "$work/wiki"

# Mirror: empty the clone (but not .git), then copy docs/wiki/ in.
find . -mindepth 1 -maxdepth 1 ! -name .git -exec rm -rf {} +
cp -a "$src/." .
git add -A

if git diff --cached --quiet; then
  echo "Wiki is already up to date with $sha."
  exit 0
fi

echo "Changes for the wiki (from $sha):"
git diff --cached --stat

if $dry_run; then
  echo "Dry run: nothing committed or pushed."
  exit 0
fi

git -c user.name="${GIT_AUTHOR_NAME:-$(git config user.name || echo 'Ember wiki sync')}" \
    -c user.email="${GIT_AUTHOR_EMAIL:-$(git config user.email || echo 'wiki-sync@users.noreply.github.com')}" \
    commit --quiet -m "Wiki: sync from $sha"
git push --quiet origin "HEAD:$wiki_branch"
echo "Wiki published from $sha."
