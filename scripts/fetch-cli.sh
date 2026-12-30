#!/bin/bash
# Puts the official CyberGhost Linux CLI in vendor/cyberghost-cli.
#
# The CLI is proprietary software of CyberGhost; it is not stored in this
# repository. By default every build downloads the current package from the
# CyberGhost website: the download page redirects to the versioned zip on
# download.cyberghostvpn.com. The zip is cached in build/cli-download and
# downloaded again when the version changes.
#
# Offline builds (no network access; the first match wins):
#   CGVPN_CLI_ZIP=path     the official cyberghostvpn-linux-x86_64-*.zip
#   CGVPN_CLI_DIR=path     an extracted 'cyberghost' folder of the official package
#   CGVPN_OFFLINE=1        or --offline: the newest zip cached in build/cli-download,
#                          then ~/Desktop/cyberghostvpn-linux-x86_64-*/cyberghost or
#                          /usr/local/cyberghost, then the CLI already in vendor/cyberghost-cli
#
# Other settings:
#   CGVPN_CLI_URL          download page (default: https://www.cyberghostvpn.com/download-linux)
#   CGVPN_CLI_SHA256       expected SHA-256 of the zip (downloaded or CGVPN_CLI_ZIP);
#                          the build fails on a mismatch
set -euo pipefail

abspath() { case "$1" in /*) printf '%s\n' "$1" ;; *) printf '%s\n' "$PWD/$1" ;; esac; }
CLI_ZIP=${CGVPN_CLI_ZIP:+$(abspath "$CGVPN_CLI_ZIP")}
CLI_DIR=${CGVPN_CLI_DIR:+$(abspath "$CGVPN_CLI_DIR")}
OFFLINE=${CGVPN_OFFLINE:-0}
[ "${1:-}" = "--offline" ] && OFFLINE=1
cd "$(dirname "$0")/.."

URL=${CGVPN_CLI_URL:-https://www.cyberghostvpn.com/download-linux}
VENDOR=vendor/cyberghost-cli
CACHE=build/cli-download
STAGE=$CACHE/stage
CURL=(curl -fsSL --retry 3 --connect-timeout 20 --proto =https --proto-redir =https)

die() { echo "error: $*" >&2; exit 1; }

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
		echo "error: unzip, python3 or bsdtar is required to extract the CyberGhost CLI" >&2
		return 1
	fi
}

zip_ok() { [ -s "$1" ] && extract_zip "$1" "" >/dev/null 2>&1; }

check_sha256() {
	local sum
	sum=$(sha256sum "$1" | cut -d' ' -f1)
	echo "SHA-256 $sum  $(basename "$1")"
	if [ -n "${CGVPN_CLI_SHA256:-}" ] && [ "$sum" != "$CGVPN_CLI_SHA256" ]; then
		die "SHA-256 mismatch for $(basename "$1") (expected $CGVPN_CLI_SHA256)"
	fi
}

# check_cli DIR: DIR must hold the CyberGhost CLI executable.
check_cli() {
	[ -f "$1/cyberghostvpn" ] || die "no cyberghostvpn in $1"
	[ "$(head -c 4 "$1/cyberghostvpn" | od -An -tx1 | tr -d ' \n')" = 7f454c46 ] ||
		die "$1/cyberghostvpn is not a Linux executable"
}

# from_zip ZIP: extracts the package's cyberghost/ folder (the folder its
# install.sh copies to /usr/local/cyberghost) into $STAGE.
from_zip() {
	local zip=$1 name tmp bin src version expected
	name=$(basename "$zip")
	zip_ok "$zip" || die "$zip is not a valid zip archive"
	check_sha256 "$zip"
	tmp=$CACHE/extract
	rm -rf "$tmp"
	mkdir -p "$tmp"
	extract_zip "$zip" "$tmp"
	bin=$(find "$tmp" -maxdepth 3 -type f -path '*/cyberghost/cyberghostvpn' | head -n1)
	[ -n "$bin" ] || die "no cyberghost/cyberghostvpn in $name; the package layout has changed"
	src=$(dirname "$bin")
	check_cli "$src"
	version=$(tr -d '[:space:]' < "$src/version" 2>/dev/null || true)
	case "$name" in
		cyberghostvpn-linux-x86_64-*.zip)
			expected=${name#cyberghostvpn-linux-x86_64-}
			expected=${expected%.zip}
			[ "$version" = "$expected" ] ||
				echo "warning: the package is named $expected but its version file says ${version:-nothing}" >&2
			;;
	esac
	rm -rf "$STAGE"
	mv "$src" "$STAGE"
	rm -rf "$tmp"
}

# from_dir DIR: copies an extracted package or an installed /usr/local/cyberghost
# into $STAGE; only the public CA certificates, never per-device keys.
from_dir() {
	local src=$1 f
	check_cli "$src"
	rm -rf "$STAGE"
	mkdir -p "$STAGE/openvpn" "$STAGE/wireguard"
	for f in cyberghostvpn version changelog readME.txt update-systemd-resolved; do
		[ -e "$src/$f" ] && cp "$src/$f" "$STAGE/$f"
	done
	for f in openvpn/ca.crt wireguard/ca.crt; do
		[ -r "$src/$f" ] && cp "$src/$f" "$STAGE/$f"
	done
	return 0
}

download() {
	command -v curl >/dev/null || die "curl is required to download the CyberGhost CLI (or build offline, see scripts/fetch-cli.sh)"
	local zip_url name zip
	echo "Resolving the CyberGhost CLI download ($URL)"
	zip_url=$("${CURL[@]}" -I -o /dev/null -w '%{url_effective}' "$URL") ||
		die "could not reach $URL. To build offline, set CGVPN_CLI_ZIP, CGVPN_CLI_DIR or CGVPN_OFFLINE=1 (see scripts/fetch-cli.sh)."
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
	local zip c
	zip=$(find "$CACHE" -maxdepth 1 -name 'cyberghostvpn-linux-x86_64-*.zip' 2>/dev/null | sort -V | tail -n1)
	if [ -n "$zip" ]; then
		echo "Offline: using cached $zip"
		from_zip "$zip"
		return
	fi
	for c in "$HOME"/Desktop/cyberghostvpn-linux-x86_64-*/cyberghost /usr/local/cyberghost; do
		if [ -x "$c/cyberghostvpn" ]; then
			echo "Offline: using the CyberGhost CLI in $c"
			from_dir "$c"
			return
		fi
	done
	if [ -x "$VENDOR/cyberghostvpn" ]; then
		echo "Offline: keeping the CyberGhost CLI already in $VENDOR"
		KEEP=1
		return
	fi
	die "offline build, but no CyberGhost CLI found. Set CGVPN_CLI_ZIP to the official zip or CGVPN_CLI_DIR to its extracted 'cyberghost' folder."
}

mkdir -p "$CACHE"
if [ -n "$CLI_ZIP" ]; then
	echo "Offline: using $CLI_ZIP"
	[ -f "$CLI_ZIP" ] || die "CGVPN_CLI_ZIP: $CLI_ZIP not found"
	from_zip "$CLI_ZIP"
elif [ -n "$CLI_DIR" ]; then
	echo "Offline: using the CyberGhost CLI in $CLI_DIR"
	[ -d "$CLI_DIR" ] || die "CGVPN_CLI_DIR: $CLI_DIR not found"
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
echo "CyberGhost CLI $(tr -d '[:space:]' < "$VENDOR/version" 2>/dev/null || echo '?') ready in $VENDOR"
