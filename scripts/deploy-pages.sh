#!/usr/bin/env bash
# Prepare the commit served by GitHub Pages: site/ from HEAD, plus the documentation under docs/.
#   scripts/deploy-pages.sh           keep the documentation already online
#   scripts/deploy-pages.sh --docs    build it again from docs/guide, right after a release
#   add --push to publish the commit, with main, in one atomic push
# Without --push, only a local Git object is created.
set -euo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")/.."
docs= push=
for option in "$@"; do
  case $option in
    --docs) docs=1 ;;
    --push) push=1 ;;
    *) sed -n '2,6s/^# //p' "$0" >&2; exit 2 ;;
  esac
done
if [[ $(git branch --show-current) != main ]]; then
  echo "Run this on main: publishing pushes it together with the pages." >&2
  exit 1
fi
if [[ -n $(git status --porcelain -- site docs/guide) ]]; then
  echo "Commit site/ and docs/guide first: pages are made from HEAD." >&2
  exit 1
fi
if [[ $docs && $(< docs/guide/version) != "$(< site/version.txt)" ]]; then
  echo "docs/guide describes $(< docs/guide/version), the website announces $(< site/version.txt): publish the release first." >&2
  exit 1
fi
git fetch --quiet origin main gh-pages
head=$(git rev-parse HEAD)
online=$(git rev-parse origin/gh-pages)

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
if [[ $docs ]]; then
  python3 scripts/docs.py
  (cd docs/guide && npm ci --no-audit --no-fund && npm run build)
  python3 scripts/docs.py --pages
  dist=$PWD/docs/guide/.vitepress/dist
  GIT_INDEX_FILE=$work/docs git --work-tree="$dist" -C "$dist" add --force --all .
  tree=$(GIT_INDEX_FILE=$work/docs git write-tree)
elif ! tree=$(git rev-parse --verify --quiet "$online:docs"); then
  echo "No documentation online yet, and the website links to it. Add --docs to publish it." >&2
  exit 1
fi

export GIT_INDEX_FILE=$work/pages
git read-tree "$head:site"
# Without this file, GitHub would run Jekyll on the pages.
git update-index --add --cacheinfo "100644,$(git hash-object -w --stdin < /dev/null),.nojekyll"
git read-tree --prefix=docs/ "$tree"
pages=$(git write-tree)
unset GIT_INDEX_FILE
if [[ $pages == "$(git rev-parse "$online^{tree}")" ]]; then
  echo "The pages online are already these. main was not pushed."
  exit 0
fi
# The public history never carries the identity of the computer.
commit=$(git -c user.name=OmniboxCreator -c user.email=OmniboxCreator@users.noreply.github.com commit-tree "$pages" -p "$online" -m "Update website${docs:+ and documentation}")
git diff --stat=100,80 --stat-count=20 "$online" "$commit"
if [[ $push ]]; then
  git push --atomic origin "$head:refs/heads/main" "$commit:refs/heads/gh-pages"
else
  echo "Ready. Review with: git diff $online $commit"
  echo "Publish with: git push --atomic origin $head:refs/heads/main $commit:refs/heads/gh-pages"
fi
