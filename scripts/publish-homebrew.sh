#!/bin/sh
# Publishes the Homebrew tap: the packaging/homebrew/ directory of `main`,
# split out as its own history, pushed to openemr-rust/homebrew-tap so
# `brew install openemr-rust/tap/openemr-rust` resolves directly (OS1.14).
#
#   scripts/publish-homebrew.sh
#
# Run scripts/update-package-manifests.sh first and commit the updated
# formula to `main`. The split is deterministic for the same history, so
# each publish is a fast-forward.
set -eu

remote="${OPENEMR_HOMEBREW_REMOTE:-git@github.com:openemr-rust/homebrew-tap.git}"
cd "$(dirname "$0")/.."

if [ ! -f packaging/homebrew/Formula/openemr-rust.rb ]; then
  echo "publish-homebrew.sh: missing packaging/homebrew/Formula/openemr-rust.rb" >&2
  exit 1
fi

commit=$(git subtree split -q --prefix=packaging/homebrew main)
git push "$remote" "$commit:refs/heads/main"
echo "Pushed $commit to $remote (brew install openemr-rust/tap/openemr-rust)"
