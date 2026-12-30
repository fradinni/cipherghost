#!/bin/bash
# Does what the "Bump version" and "Release" workflows do, on this machine:
# bumps the version, builds every package in the Ubuntu 22.04 container,
# checks them, pushes the "Release vX.Y.Z" commit and its tag to main and
# publishes the GitHub release. No GitHub Actions minutes are used for the
# build: the Release workflow started by the push finds the tag and stops.
#
# Usage:
#   scripts/release-local.sh patch|minor|major|X.Y.Z [options]   bump, build and publish
#   scripts/release-local.sh [options]                           build and publish the current version
#
# Options:
#   --summary TEXT   summary paragraph for the changelog and release notes (with a bump)
#   --native         build with the host toolchain instead of the container
#   --offline        use a local CyberGhost CLI (see scripts/build.sh)
#   --skip-build     publish the artifacts already in release/, built from this commit
#   --no-publish     stop after the build and the checks: nothing is pushed or published
#   -y, --yes        push and publish without asking
#
# Needs push access to origin and the GitHub CLI logged in (gh auth login).
# When a step fails after the bump, the release commit stays local: fix the
# problem and run the script again without a version argument to resume.
set -euo pipefail
cd "$(dirname "$0")/.."

die() { echo "error: $*" >&2; exit 1; }

KIND=""
SUMMARY=""
BUILD_ARGS=()
SKIP_BUILD=0
PUBLISH=1
YES=0
while [ $# -gt 0 ]; do
	case "$1" in
		--summary) shift; SUMMARY=${1:-} ;;
		--native|--offline) BUILD_ARGS+=("$1") ;;
		--skip-build) SKIP_BUILD=1 ;;
		--no-publish) PUBLISH=0 ;;
		-y|--yes) YES=1 ;;
		-h|--help) sed -n '2,22p' "$0" | sed 's/^# \{0,1\}//'; exit 0 ;;
		-*) die "unknown option: $1" ;;
		*) [ -z "$KIND" ] || die "only one version argument"; KIND=$1 ;;
	esac
	shift
done
[ -z "$SUMMARY" ] || [ -n "$KIND" ] || die "--summary needs a version bump (patch, minor, major or X.Y.Z)"
[ "$SKIP_BUILD" = 0 ] || [ -z "$KIND" ] || die "--skip-build publishes an existing build: it cannot be combined with a bump"

BRANCH=$(git symbolic-ref --short -q HEAD || true)
[ "$BRANCH" = main ] || die "releases are only published from main (on '${BRANCH:-detached HEAD}')"
git diff --quiet HEAD -- || die "the working tree has uncommitted changes; commit or stash them first"
if [ "$PUBLISH" = 1 ]; then
	command -v gh >/dev/null || die "the GitHub CLI (gh) is required to publish (or use --no-publish)"
	gh auth status >/dev/null 2>&1 || die "gh is not logged in: run gh auth login"
fi
git fetch -q --tags origin main || die "cannot fetch main and the tags from origin"
git merge-base --is-ancestor origin/main HEAD ||
	die "main is behind or has diverged from origin/main: pull first"

VERSION=""
BUMPED=0
PUSHED=0
on_exit() {
	local status=$?
	if [ "$status" != 0 ] && [ "$BUMPED" = 1 ] && [ "$PUSHED" = 0 ]; then
		echo >&2
		echo "The \"Release v$VERSION\" commit is still local. Fix the problem and run" >&2
		echo "scripts/release-local.sh again (without a version) to resume, or drop it: git reset --hard HEAD~1" >&2
	fi
}
trap on_exit EXIT

if [ -n "$KIND" ]; then
	# without its "push it to main" hint: that push would build on GitHub
	bash scripts/bump-version.sh "$KIND" --summary "$SUMMARY" | grep -v '^Committed "Release v'
	BUMPED=1
	echo "Committed \"Release v$(bash scripts/bump-version.sh --current)\" (local)."
	echo
fi
VERSION=$(bash scripts/bump-version.sh --current)
TAG=v$VERSION
SHA=$(git rev-parse HEAD)

bash scripts/bump-version.sh --check >/dev/null
grep -q "^## \[$VERSION\]" CHANGELOG.md || die "CHANGELOG.md has no entry for $VERSION"
TAG_SHA=$(git rev-parse -q --verify "refs/tags/$TAG^{commit}" || true)
[ -z "$TAG_SHA" ] || [ "$TAG_SHA" = "$SHA" ] || die "tag $TAG already exists on another commit ($TAG_SHA)"
if [ "$PUBLISH" = 1 ] && gh release view "$TAG" >/dev/null 2>&1; then
	die "$TAG is already released"
fi

if [ "$SKIP_BUILD" = 0 ]; then
	echo "==> Building $TAG"
	bash scripts/build.sh "${BUILD_ARGS[@]}"
fi

echo "==> Checking the artifacts"
ARTIFACTS=("CyberGhost_VPN-$VERSION-x86_64.AppImage" "cyberghost-vpn-gui_${VERSION}_amd64.deb"
	"cyberghost-vpn-gui-$VERSION-1.x86_64.rpm" "cyberghost-vpn-gui-$VERSION-1-x86_64.pkg.tar.zst"
	"CyberGhost_VPN-$VERSION-linux-x86_64-setup.run" "cyberghost-vpn-gui-$VERSION-linux-x86_64.tar.gz")
for f in "${ARTIFACTS[@]}" BUILDINFO SHA256SUMS; do
	[ -s "release/$f" ] || die "missing release/$f"
done
(cd release && sha256sum --quiet -c SHA256SUMS) || die "release/SHA256SUMS does not match the artifacts"
BUILT=$(awk '$1 == "GUI" { print $2, $3; exit }' release/BUILDINFO)
[ "$BUILT" = "$VERSION $SHA" ] || die "release/ was built from '$BUILT', not $VERSION at $SHA: build again"
cat release/BUILDINFO

mkdir -p build
bash scripts/release-notes.sh "$VERSION" release > build/release-notes.md

if [ "$PUBLISH" = 0 ]; then
	echo
	echo "Built and checked $TAG in release/; release notes in build/release-notes.md. Nothing was pushed."
	echo "Publish this build with: scripts/release-local.sh --skip-build"
	trap - EXIT
	exit 0
fi

AHEAD=$(git rev-list --count origin/main..HEAD)
echo
echo "Ready to publish $TAG: push $AHEAD commit(s) to main with the tag, then create the GitHub release."
if [ "$YES" = 0 ]; then
	[ -t 0 ] || die "not a terminal: pass --yes to publish without asking"
	read -r -p "Publish $TAG? [y/N] " answer
	case "$answer" in
		y|Y|yes|YES) ;;
		*) die "cancelled: nothing was pushed" ;;
	esac
fi

[ -n "$TAG_SHA" ] || git tag "$TAG" "$SHA"
# One atomic push: the Release workflow that the new package.json starts sees
# the tag, so it does not build or publish anything.
git push --atomic origin "$SHA:refs/heads/main" "refs/tags/$TAG"
PUSHED=1

(
	cd release
	gh release create "$TAG" --verify-tag \
		--title "CyberGhost VPN for Linux $VERSION" \
		--notes-file ../build/release-notes.md \
		"${ARTIFACTS[@]}" BUILDINFO SHA256SUMS
) || die "the release was not created; main and $TAG are pushed: run scripts/release-local.sh --skip-build to retry"
