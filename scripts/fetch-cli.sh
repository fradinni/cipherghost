#!/bin/bash
# Puts the official Linux CLI in vendor/cli.
#
# The CLI is proprietary software of its vendor; it is not stored in this
# repository. By default every build downloads the current package from the
# vendor's website: the download page redirects to the versioned zip on
# download.cyberghostvpn.com. The zip is cached in build/cli-download and
# downloaded again when the version changes.
#
# Offline builds (no network access; the first match wins):
#   CIPHERGHOST_CLI_ZIP=path        the official cyberghostvpn-linux-x86_64-*.zip
#   CIPHERGHOST_CLI_DIR=path        an extracted 'cyberghost' folder of the official package
#   CIPHERGHOST_OFFLINE=1           or --offline: the newest zip cached in build/cli-download,
#                                   then the newest ~/Desktop/cyberghostvpn-linux-x86_64-*/cyberghost
#                                   or /usr/local/cyberghost, then the CLI already in vendor/cli
#
# Checksums: scripts/cli.sha256 pins every known CLI version, one line each:
#   <version> <SHA-256 of the zip> <SHA-256 of cyberghost/cyberghostvpn>
# The build fails when the zip or the executable does not match the pin of its
# version, and when the version is not pinned yet. After checking a new CLI
# release, add its line to scripts/cli.sha256; CIPHERGHOST_CLI_ACCEPT_NEW=1 builds
# it once without a pin and prints that line.
#
# Other settings:
#   CIPHERGHOST_CLI_URL             download page (default: https://www.cyberghostvpn.com/download-linux)
#   CIPHERGHOST_CLI_SHA256          expected SHA-256 of the zip (downloaded or CIPHERGHOST_CLI_ZIP),
#                                   used instead of scripts/cli.sha256; the build fails on a mismatch
#   CIPHERGHOST_CLI_ACCEPT_NEW=1    accept a CLI version that scripts/cli.sha256 does not pin
set -euo pipefail

abspath() { case "$1" in /*) printf '%s\n' "$1" ;; *) printf '%s\n' "$PWD/$1" ;; esac; }
CLI_ZIP=${CIPHERGHOST_CLI_ZIP:+$(abspath "$CIPHERGHOST_CLI_ZIP")}
CLI_DIR=${CIPHERGHOST_CLI_DIR:+$(abspath "$CIPHERGHOST_CLI_DIR")}
OFFLINE=${CIPHERGHOST_OFFLINE:-0}
[ "${1:-}" = "--offline" ] && OFFLINE=1
cd "$(dirname "$0")/.."

URL=${CIPHERGHOST_CLI_URL:-https://www.cyberghostvpn.com/download-linux}
VENDOR=vendor/cli
CACHE=build/cli-download
STAGE=$CACHE/stage
PINS=scripts/cli.sha256
CURL=(curl -fsSL --retry 3 --retry-delay 2 --connect-timeout 20 --speed-limit 1024 --speed-time 60
	--proto '=https' --proto-redir '=https')
# files every CLI package must provide
REQUIRED=(cyberghostvpn version openvpn/ca.crt wireguard/ca.crt)

die() { echo "error: $*" >&2; exit 1; }
warn() { echo "warning: $*" >&2; }

trap 'rm -rf "$CACHE/extract"' EXIT

# extract_zip ZIP DEST: extracts ZIP into DEST, or only tests it when DEST is empty.
extract_zip() {
	if command -v unzip >/dev/null; then
		if [ -z "$2" ]; then unzip -tqq "$1"; else unzip -qo "$1" -d "$2"; fi
	elif command -v python3 >/dev/null; then
		python3 - "$1" "$2" <<-'EOF'
			import sys, zipfile
			with zipfile.ZipFile(sys.argv[1]) as z:
			    if z.testzip() is not None:
			        sys.exit(1)
			    if sys.argv[2]:
			        z.extractall(sys.argv[2])
		EOF
	elif command -v bsdtar >/dev/null; then
		if [ -z "$2" ]; then bsdtar -tf "$1" >/dev/null; else bsdtar -xf "$1" -C "$2"; fi
	else
		echo "error: unzip, python3 or bsdtar is required to extract the official CLI" >&2
		return 1
	fi
}

# zip_has_links ZIP: true when ZIP holds a symbolic link.
zip_has_links() {
	if command -v unzip >/dev/null; then
		unzip -Z "$1" | awk '$1 ~ /^l/ && length($1) == 10 { found = 1 } END { exit !found }'
	elif command -v python3 >/dev/null; then
		python3 - "$1" <<-'EOF'
			import stat, sys, zipfile
			with zipfile.ZipFile(sys.argv[1]) as z:
			    links = [i for i in z.infolist() if stat.S_ISLNK(i.external_attr >> 16)]
			sys.exit(0 if links else 1)
		EOF
	else
		bsdtar -tvf "$1" | awk '$1 ~ /^l/ { found = 1 } END { exit !found }'
	fi
}

zip_ok() { [ -s "$1" ] && extract_zip "$1" "" >/dev/null 2>&1; }

sha256() { sha256sum "$1" | cut -d' ' -f1; }

# pin VERSION FIELD: the SHA-256 that scripts/cli.sha256 pins for VERSION
# (field 2: the zip, field 3: cyberghostvpn), or nothing.
pin() { awk -v v="$1" -v f="$2" '$1 == v { print $f; exit }' "$PINS" 2>/dev/null || true; }

# cli_version DIR: the version file of the CLI in DIR, checked for sane characters.
cli_version() {
	local v
	v=$(tr -d '[:space:]' < "$1/version")
	case "$v" in
		""|*[!0-9A-Za-z.+~-]*) die "$1/version holds an invalid version: '$v'" ;;
	esac
	printf '%s\n' "$v"
}

# unpinned VERSION: the policy for a version scripts/cli.sha256 does not know.
unpinned() {
	if [ "${CIPHERGHOST_CLI_ACCEPT_NEW:-0}" = 1 ]; then
		warn "Official CLI $1 is not pinned in $PINS; accepted because CIPHERGHOST_CLI_ACCEPT_NEW=1."
	else
		die "Official CLI $1 is not pinned in $PINS. Check the new release, then add its line to $PINS (CIPHERGHOST_CLI_ACCEPT_NEW=1 builds it once and prints the line)."
	fi
}

# verify_binary DIR: the cyberghostvpn in DIR must match the pin of its version.
verify_binary() {
	local version sum expected
	version=$(cli_version "$1")
	sum=$(sha256 "$1/cyberghostvpn")
	expected=$(pin "$version" 3)
	if [ -z "$expected" ]; then
		unpinned "$version"
		echo "New pin (the zip SHA-256 is unknown here: take it from the official zip): $version <zip-sha256> $sum"
	elif [ "$sum" != "$expected" ]; then
		die "SHA-256 mismatch for cyberghostvpn $version in $1: got $sum, $PINS pins $expected"
	fi
}

# missing_files DIR: the required files that DIR lacks (missing, empty or unreadable).
missing_files() {
	local f out=""
	for f in "${REQUIRED[@]}"; do
		if [ ! -r "$1/$f" ] || [ ! -s "$1/$f" ]; then
			out="$out $f"
		fi
	done
	printf '%s' "${out# }"
}

# check_cli DIR: DIR must hold the x86-64 Linux executable of the official CLI.
check_cli() {
	local bin=$1/cyberghostvpn
	[ -f "$bin" ] || die "no cyberghostvpn in $1"
	# ELF magic, 64-bit (EI_CLASS 2), little-endian (EI_DATA 1)
	[ "$(head -c 6 "$bin" | od -An -tx1 | tr -d ' \n')" = 7f454c460201 ] ||
		die "$bin is not a 64-bit Linux executable"
	# e_machine 0x3e: x86-64
	[ "$(od -An -tx1 -j18 -N2 "$bin" | tr -d ' \n')" = 3e00 ] ||
		die "$bin is not an x86-64 executable"
}

# check_tree DIR [HINT]: DIR must be a complete CLI package.
check_tree() {
	local missing
	missing=$(missing_files "$1")
	[ -z "$missing" ] || die "the official CLI in $1 is incomplete (missing, empty or unreadable: $missing).${2:+ $2}"
	check_cli "$1"
}

# from_zip ZIP: extracts the package's cyberghost/ folder (the folder its
# install.sh copies to /usr/local/cyberghost) into $STAGE.
from_zip() {
	local zip=$1 name tmp bin src version expected sum binsum
	name=$(basename "$zip")
	zip_ok "$zip" || die "$zip is not a valid zip archive"
	! zip_has_links "$zip" || die "$name contains symbolic links; refusing to extract it"
	sum=$(sha256 "$zip")
	echo "SHA-256 $sum  $name"
	tmp=$CACHE/extract
	rm -rf "$tmp"
	mkdir -p "$tmp"
	extract_zip "$zip" "$tmp"
	bin=$(find "$tmp" -maxdepth 3 -type f -path '*/cyberghost/cyberghostvpn' | head -n1)
	[ -n "$bin" ] || die "no cyberghost/cyberghostvpn in $name; the package layout has changed"
	src=$(dirname "$bin")
	check_tree "$src"
	version=$(cli_version "$src")
	case "$name" in
		cyberghostvpn-linux-x86_64-*.zip)
			expected=${name#cyberghostvpn-linux-x86_64-}
			expected=${expected%.zip}
			[ "$version" = "$expected" ] ||
				warn "the package is named $expected but its version file says $version"
			;;
	esac

	binsum=$(sha256 "$src/cyberghostvpn")
	if [ -n "${CIPHERGHOST_CLI_SHA256:-}" ]; then
		[ "$sum" = "$CIPHERGHOST_CLI_SHA256" ] || die "SHA-256 mismatch for $name (expected $CIPHERGHOST_CLI_SHA256)"
	else
		expected=$(pin "$version" 2)
		if [ -z "$expected" ]; then
			unpinned "$version"
			echo "New pin, add it to $PINS once checked: $version $sum $binsum"
		elif [ "$sum" != "$expected" ]; then
			die "SHA-256 mismatch for $name: got $sum, $PINS pins $version to $expected"
		else
			expected=$(pin "$version" 3)
			[ -z "$expected" ] || [ "$binsum" = "$expected" ] ||
				die "SHA-256 mismatch for cyberghostvpn in $name: got $binsum, $PINS pins $expected"
			echo "Official CLI $version matches its pin in $PINS"
		fi
	fi

	rm -rf "$STAGE"
	mv "$src" "$STAGE"
	rm -rf "$tmp"
	check_tree "$STAGE"
}

# from_dir DIR: copies an extracted package or an installed /usr/local/cyberghost
# into $STAGE; only the public CA certificates, never per-device keys.
from_dir() {
	local src=$1 f
	check_tree "$src" "An installed /usr/local/cyberghost keeps openvpn/ readable by root only: use the official zip (CIPHERGHOST_CLI_ZIP) or its extracted 'cyberghost' folder (CIPHERGHOST_CLI_DIR) instead."
	verify_binary "$src"
	rm -rf "$STAGE"
	mkdir -p "$STAGE/openvpn" "$STAGE/wireguard"
	for f in cyberghostvpn version changelog readME.txt update-systemd-resolved openvpn/ca.crt wireguard/ca.crt; do
		if [ -e "$src/$f" ]; then
			cp "$src/$f" "$STAGE/$f"
		fi
	done
	check_tree "$STAGE"
}

download() {
	command -v curl >/dev/null || die "curl is required to download the official CLI (or build offline, see scripts/fetch-cli.sh)"
	local zip_url name zip
	echo "Resolving the official CLI download ($URL)"
	# HEAD first; some servers refuse it, then a one-byte ranged GET
	zip_url=$("${CURL[@]}" --max-time 30 -I -o /dev/null -w '%{url_effective}' "$URL" 2>/dev/null) ||
		zip_url=$("${CURL[@]}" --max-time 30 -r 0-0 -o /dev/null -w '%{url_effective}' "$URL") ||
		die "could not reach $URL. To build offline, set CIPHERGHOST_CLI_ZIP, CIPHERGHOST_CLI_DIR or CIPHERGHOST_OFFLINE=1 (see scripts/fetch-cli.sh)."
	name=$(basename "${zip_url%%\?*}")
	case "$name" in
		cyberghostvpn-linux-x86_64-*.zip) ;;
		*) die "$URL did not lead to a cyberghostvpn-linux-x86_64-*.zip download (got: $zip_url)" ;;
	esac
	zip=$CACHE/$name
	if zip_ok "$zip"; then
		echo "Using cached $zip"
	else
		echo "Downloading $zip_url"
		rm -f "$zip.part"
		"${CURL[@]}" -o "$zip.part" "$zip_url" || { rm -f "$zip.part"; die "download failed"; }
		zip_ok "$zip.part" || { rm -f "$zip.part"; die "the downloaded file is not a valid zip archive"; }
		mv -f "$zip.part" "$zip"
		# keep only the current version in the cache
		find "$CACHE" -maxdepth 1 -name 'cyberghostvpn-linux-x86_64-*.zip' ! -name "$name" -delete
	fi
	from_zip "$zip"
}

# offline: the newest cached zip, then a local package or installation.
offline() {
	local zip c desktop missing
	zip=$(find "$CACHE" -maxdepth 1 -name 'cyberghostvpn-linux-x86_64-*.zip' 2>/dev/null | sort -V | tail -n1)
	if [ -n "$zip" ]; then
		echo "Offline: using cached $zip"
		from_zip "$zip"
		return
	fi
	desktop=$(printf '%s\n' "$HOME"/Desktop/cyberghostvpn-linux-x86_64-*/cyberghost | sort -V | tail -n1)
	for c in "$desktop" /usr/local/cyberghost; do
		[ -x "$c/cyberghostvpn" ] || continue
		missing=$(missing_files "$c")
		if [ -n "$missing" ]; then
			echo "Offline: skipping $c (missing, empty or unreadable: $missing)"
			continue
		fi
		echo "Offline: using the official CLI in $c"
		from_dir "$c"
		return
	done
	if [ -x "$VENDOR/cyberghostvpn" ]; then
		echo "Offline: keeping the official CLI already in $VENDOR"
		check_tree "$VENDOR" "Run scripts/fetch-cli.sh with network access, or set CIPHERGHOST_CLI_ZIP or CIPHERGHOST_CLI_DIR."
		verify_binary "$VENDOR"
		KEEP=1
		return
	fi
	die "offline build, but no official CLI found. Set CIPHERGHOST_CLI_ZIP to the official zip or CIPHERGHOST_CLI_DIR to its extracted 'cyberghost' folder."
}

mkdir -p "$CACHE"
if [ -n "$CLI_ZIP" ]; then
	echo "Offline: using $CLI_ZIP"
	[ -f "$CLI_ZIP" ] || die "CIPHERGHOST_CLI_ZIP: $CLI_ZIP not found"
	from_zip "$CLI_ZIP"
elif [ -n "$CLI_DIR" ]; then
	echo "Offline: using the official CLI in $CLI_DIR"
	[ -d "$CLI_DIR" ] || die "CIPHERGHOST_CLI_DIR: $CLI_DIR not found"
	from_dir "$CLI_DIR"
elif [ "$OFFLINE" = 1 ]; then
	offline
else
	download
fi
[ "${KEEP:-0}" = 1 ] && exit 0

chmod 755 "$STAGE/cyberghostvpn"
[ -e "$STAGE/update-systemd-resolved" ] && chmod 755 "$STAGE/update-systemd-resolved"
rm -rf "$VENDOR"
mkdir -p "$(dirname "$VENDOR")"
mv "$STAGE" "$VENDOR"
echo "Official CLI $(tr -d '[:space:]' < "$VENDOR/version" 2>/dev/null || echo '?') ready in $VENDOR"
