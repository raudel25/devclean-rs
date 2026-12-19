#!/usr/bin/env bash
# Publishes a release from develop:
#   1. bumps the version in Cargo.toml (and Cargo.lock);
#   2. turns the [Unreleased] section of CHANGELOG.md into the new version with today's date;
#   3. runs the tests and commits on develop;
#   4. merges develop into main and pushes both branches.
# The push to main makes GitHub Actions build the artifacts and publish the release vX.Y.Z.
#
# The first release (no origin/main yet) creates main from develop.
#
# usage: scripts/release.sh <major|minor|patch|X.Y.Z> [--dry-run]
set -euo pipefail
cd "$(dirname "$0")/.."

die() {
    echo "release: $*" >&2
    exit 1
}

bump=""
dry_run=false
for arg in "$@"; do
    case "$arg" in
        --dry-run) dry_run=true ;;
        *) bump="$arg" ;;
    esac
done
[[ -n "$bump" ]] || die "usage: scripts/release.sh <major|minor|patch|X.Y.Z> [--dry-run]"

[[ "$(git branch --show-current)" == develop ]] || die "releases are made from develop"
[[ -z "$(git status --porcelain)" ]] || die "the working tree has uncommitted changes"
git fetch -q origin
[[ "$(git rev-parse develop)" == "$(git rev-parse origin/develop)" ]] || die "develop is not in sync with origin/develop (pull or push first)"
# the first release creates main
first_release=false
git rev-parse -q --verify refs/remotes/origin/main >/dev/null || first_release=true
if ! $first_release && git rev-parse -q --verify refs/heads/main >/dev/null && [[ "$(git rev-parse main)" != "$(git rev-parse origin/main)" ]]; then
    die "the local main differs from origin/main"
fi

current="$(grep -m1 '^version' Cargo.toml | cut -d'"' -f2)"
IFS=. read -r major minor patch <<< "$current"
case "$bump" in
    major) new="$((major + 1)).0.0" ;;
    minor) new="$major.$((minor + 1)).0" ;;
    patch) new="$major.$minor.$((patch + 1))" ;;
    [0-9]*.[0-9]*.[0-9]*) new="$bump" ;;
    *) die "unknown version: $bump" ;;
esac
git rev-parse -q --verify "refs/tags/v$new" >/dev/null && die "v$new already exists"
git ls-remote --exit-code --tags origin "refs/tags/v$new" >/dev/null 2>&1 && die "v$new already exists on origin"

notes="$(awk '/^## \[Unreleased\]/ { found = 1; next } found && /^## / { exit } found { print }' CHANGELOG.md)"
[[ -n "$(tr -d '[:space:]' <<< "$notes")" ]] || die "the [Unreleased] section of CHANGELOG.md is empty"

echo "Release v$new (current version $current)"
echo "$notes"
if $dry_run; then
    echo
    echo "(dry run: nothing was changed)"
    exit 0
fi

# if anything fails before the commit, leave the files as they were
trap 'git checkout -- Cargo.toml Cargo.lock CHANGELOG.md 2>/dev/null; die "aborted, files restored"' ERR

today="$(date +%Y-%m-%d)"
perl -0pi -e "s/^version = \"[^\"]*\"/version = \"$new\"/m" Cargo.toml
perl -0pi -e "s/^## \[Unreleased\]\n/## [Unreleased]\n\n## [$new] - $today\n/m" CHANGELOG.md
cargo update -p devclean-rs --offline --quiet
cargo test --offline --quiet

# [skip ci]: the push to develop must not run CI; the release workflow on main tests the same code
git commit -q -am "Release v$new [skip ci]"
trap - ERR

git push -q origin develop
if $first_release; then
    # a commit of its own: GitHub runs no workflow for a push whose last
    # commit says [skip ci], as the release commit of develop does
    git checkout -q -B main develop
    git commit -q --allow-empty -m "Release v$new"
else
    git checkout -q -B main origin/main
    git merge -q --no-ff develop -m "Release v$new"
fi
git push -q origin main
git checkout -q develop

echo
echo "Pushed v$new to main: GitHub Actions is publishing the release."
echo "Follow it with: gh run watch \$(gh run list --workflow release.yml --limit 1 --json databaseId -q '.[0].databaseId')"
