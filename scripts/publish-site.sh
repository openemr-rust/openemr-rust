#!/bin/sh
# Publishes the website: the openemr-rust.github.io/ directory of `main`,
# split out as its own history, pushed to the repository GitHub Pages
# serves https://openemr-rust.github.io from. That repository's
# .github/workflows/deploy.yml builds and deploys it.
#
#   scripts/publish-site.sh
#
# Sync the content first (`cd openemr-rust.github.io && pnpm run sync`) and
# merge it to main: the deploy builds from the committed content/. The
# split is the same every time for the same history, so each publish is a
# fast-forward.
set -eu

remote="${OPENEMR_SITE_REMOTE:-git@github.com:openemr-rust/openemr-rust.github.io.git}"
cd "$(dirname "$0")/.."
commit=$(git subtree split -q --prefix=openemr-rust.github.io main)
git push "$remote" "$commit:refs/heads/main"
echo "Pushed $commit; the deploy runs at https://github.com/openemr-rust/openemr-rust.github.io/actions"
