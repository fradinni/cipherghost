#!/bin/bash
# Bumps the app version everywhere it is written, records the release in
# CHANGELOG.md and commits it as "Release vX.Y.Z". Pushing that commit to main
# makes .github/workflows/release.yml build the packages and publish the
# GitHub release (the "Bump version" workflow does all of this from GitHub).
#
# Usage:
#   scripts/bump-version.sh patch|minor|major|X.Y.Z [--summary TEXT] [--no-commit]
#   scripts/bump-version.sh --check      every version field matches package.json
#   scripts/bump-version.sh --current    prints the current version
#
# The changelog entry is the "## [Unreleased]" section of CHANGELOG.md when it
# has content, otherwise the subjects of the commits since the last release.
# --summary adds a paragraph above it. The privileged helper keeps its own
# version (helper/Cargo.toml): bump it by hand when its interface changes.
set -euo pipefail
cd "$(dirname "$0")/.."

die() { echo "error: $*" >&2; exit 1; }

current() { node -p "require('./package.json').version"; }

# versions: "<file> <version>" for every place the app version is written.
versions() {
	echo "package.json $(current)"
	echo "package-lock.json $(node -p "require('./package-lock.json').version")"
	echo "package-lock.json(packages) $(node -p "require('./package-lock.json').packages[''].version")"
	echo "src-tauri/tauri.conf.json $(node -p "require('./src-tauri/tauri.conf.json').version")"
	echo "src-tauri/Cargo.toml $(awk -F'"' '/^\[/ { p = ($0 == "[package]") } p && $1 ~ /^version *= */ { print $2; exit }' src-tauri/Cargo.toml)"
	echo "src-tauri/Cargo.lock $(awk -F'"' '$0 == "name = \"cipherghost\"" { getline; print $2; exit }' src-tauri/Cargo.lock)"
	echo "src/lib/mock.ts $(sed -n 's/.*appVersion: "\([^"]*\)".*/\1/p' src/lib/mock.ts)"
	echo "packaging/io.github.fradinni.cipherghost.metainfo.xml $(sed -n 's/.*<release version="\([^"]*\)".*/\1/p' packaging/io.github.fradinni.cipherghost.metainfo.xml | head -n1)"
	echo "CHANGELOG.md $(sed -n 's/^## \[\([0-9][^]]*\)\].*/\1/p' CHANGELOG.md | head -n1)"
}

check() {
	local want bad=0 file v
	want=$(current)
	while read -r file v; do
		if [ "$v" != "$want" ]; then
			echo "$file: version '${v}' does not match package.json ($want)" >&2
			bad=1
		fi
	done < <(versions)
	[ "$bad" = 0 ] || exit 1
	echo "All version fields are $want"
}

next_version() {
	local cur=$1 kind=$2 major minor patch
	[[ "$cur" =~ ^([0-9]+)\.([0-9]+)\.([0-9]+)$ ]] || die "package.json version '$cur' is not X.Y.Z"
	major=${BASH_REMATCH[1]} minor=${BASH_REMATCH[2]} patch=${BASH_REMATCH[3]}
	case "$kind" in
		patch) echo "$major.$minor.$((patch + 1))" ;;
		minor) echo "$major.$((minor + 1)).0" ;;
		major) echo "$((major + 1)).0.0" ;;
		*)
			[[ "$kind" =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]] || die "expected patch, minor, major or X.Y.Z, got '$kind'"
			[ "$(printf '%s\n%s\n' "$cur" "$kind" | sort -V | tail -n1)" = "$kind" ] && [ "$kind" != "$cur" ] ||
				die "$kind is not newer than $cur"
			echo "$kind"
			;;
	esac
}

# last_release: the commit of the previous release: its tag, else its
# "Release v" commit, else the last change of the version in package.json.
last_release() {
	git describe --tags --abbrev=0 --match 'v[0-9]*' 2>/dev/null ||
		git log -1 --format=%H --grep='^Release v[0-9]' 2>/dev/null | grep . ||
		git log -1 --format=%H -G'"version"' -- package.json 2>/dev/null || true
}

# unreleased: the entries of the "## [Unreleased]" section.
unreleased() {
	awk '/^## \[Unreleased\]/ { on = 1; next } /^## / { on = 0 } on' CHANGELOG.md | sed '/[^[:space:]]/,$!d'
}

changelog_entry() {
	local version=$1 summary=$2 since entries
	entries=$(unreleased)
	if [ -z "$entries" ]; then
		since=$(last_release)
		entries=$(git log --no-merges --format='- %s' ${since:+"$since..HEAD"} |
			grep -v -e '^- Release v[0-9]' || true)
	fi
	[ -n "$entries" ] || entries="- Maintenance release."
	echo "## [$version] - $(date -u +%Y-%m-%d)"
	echo
	if [ -n "$summary" ]; then
		echo "$summary"
		echo
	fi
	echo "$entries"
}

write_changelog() {
	local entry=$1 tmp
	tmp=$(mktemp)
	# Drop the [Unreleased] entries (now released), keep its heading, and put
	# the new entry before the previous release.
	ENTRY=$entry awk '
		/^## \[Unreleased\]/ { print; print ""; skip = 1; next }
		skip && /^## / { skip = 0 }
		skip { next }
		!done && /^## \[[0-9]/ { print ENVIRON["ENTRY"]; print ""; done = 1 }
		{ print }
		END { if (!done) { print ""; print ENVIRON["ENTRY"] } }
	' CHANGELOG.md > "$tmp"
	cat -s "$tmp" > CHANGELOG.md
	rm -f "$tmp"
}

set_versions() {
	local old=$1 new=$2 today
	today=$(date -u +%Y-%m-%d)
	OLD=$old NEW=$new node -e '
		const fs = require("fs");
		const edit = (file, fn) => {
			const data = JSON.parse(fs.readFileSync(file, "utf8"));
			fn(data);
			fs.writeFileSync(file, JSON.stringify(data, null, 2) + "\n");
		};
		edit("package.json", (d) => { d.version = process.env.NEW; });
		edit("package-lock.json", (d) => { d.version = process.env.NEW; d.packages[""].version = process.env.NEW; });
		edit("src-tauri/tauri.conf.json", (d) => { d.version = process.env.NEW; });
	'
	awk -v new="$new" '
		/^\[/ { p = ($0 == "[package]") }
		p && !done && /^version *= */ { print "version = \"" new "\""; done = 1; next }
		{ print }
	' src-tauri/Cargo.toml > src-tauri/Cargo.toml.new && mv src-tauri/Cargo.toml.new src-tauri/Cargo.toml
	awk -v new="$new" '
		$0 == "name = \"cipherghost\"" { print; getline; print "version = \"" new "\""; next }
		{ print }
	' src-tauri/Cargo.lock > src-tauri/Cargo.lock.new && mv src-tauri/Cargo.lock.new src-tauri/Cargo.lock
	sed -i "s/appVersion: \"[^\"]*\"/appVersion: \"$new\"/" src/lib/mock.ts
	sed -i "s|^\([[:space:]]*\)<releases>|&\n\1  <release version=\"$new\" date=\"$today\"/>|" packaging/io.github.fradinni.cipherghost.metainfo.xml
	# file names in the README: CipherGhost-1.0.0-..., cipherghost_1.0.0_amd64.deb, ...
	sed -i "s/\([-_]\)${old//./\\.}\([-_]\)/\1$new\2/g" README.md
}

COMMIT=1
SUMMARY=""
KIND=""
while [ $# -gt 0 ]; do
	case "$1" in
		--check) check; exit 0 ;;
		--current) current; exit 0 ;;
		--no-commit) COMMIT=0 ;;
		--summary) shift; SUMMARY=${1:-} ;;
		-h|--help) sed -n '2,16p' "$0" | sed 's/^# \{0,1\}//'; exit 0 ;;
		-*) die "unknown option: $1" ;;
		*) [ -z "$KIND" ] || die "only one version argument"; KIND=$1 ;;
	esac
	shift
done
[ -n "$KIND" ] || die "usage: $0 patch|minor|major|X.Y.Z [--summary TEXT] [--no-commit]"

check >/dev/null || die "the version fields disagree; fix them first (scripts/bump-version.sh --check)"
# The release workflow creates the tags on GitHub: fetch them to find the last release.
git fetch -q --tags origin 2>/dev/null || true
OLD=$(current)
NEW=$(next_version "$OLD" "$KIND")
if [ "$COMMIT" = 1 ] && ! git diff --quiet HEAD --; then
	die "the working tree has uncommitted changes; commit them first or use --no-commit"
fi
if git rev-parse -q --verify "refs/tags/v$NEW" >/dev/null; then
	die "tag v$NEW already exists"
fi

ENTRY=$(changelog_entry "$NEW" "$SUMMARY")
set_versions "$OLD" "$NEW"
write_changelog "$ENTRY"
check >/dev/null

echo "$OLD -> $NEW"
echo
echo "$ENTRY"
FILES=(package.json package-lock.json src-tauri/tauri.conf.json src-tauri/Cargo.toml src-tauri/Cargo.lock
	src/lib/mock.ts packaging/io.github.fradinni.cipherghost.metainfo.xml README.md CHANGELOG.md)
if [ "$COMMIT" = 1 ]; then
	git add -- "${FILES[@]}"
	git commit -q -m "Release v$NEW" -- "${FILES[@]}"
	echo
	echo "Committed \"Release v$NEW\". Push it to main to publish the release: git push origin HEAD:main"
fi
