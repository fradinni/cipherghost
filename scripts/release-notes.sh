#!/bin/bash
# Writes the GitHub release notes of a version to stdout: what the app is,
# what changed (its CHANGELOG.md entry), the downloads, how to install them,
# the bundled CyberGhost CLI and the checksums.
#
# Usage: scripts/release-notes.sh [VERSION] [RELEASE_DIR]
#   VERSION       default: package.json
#   RELEASE_DIR   built artifacts with BUILDINFO and SHA256SUMS (default: release)
#   GITHUB_REPOSITORY  owner/name, for the comparison link (set by GitHub Actions)
set -euo pipefail
cd "$(dirname "$0")/.."

V=${1:-$(node -p "require('./package.json').version")}
DIR=${2:-release}
REPO=${GITHUB_REPOSITORY:-$(git remote get-url origin 2>/dev/null | sed -E 's#^(git@|https://)github\.com[:/]##; s#\.git$##')}

changes=$(awk -v v="$V" '
	index($0, "## [" v "]") == 1 { on = 1; next }
	on && /^## / { exit }
	on
' CHANGELOG.md | sed '/./,$!d')
[ -n "$changes" ] || { echo "error: CHANGELOG.md has no entry for $V" >&2; exit 1; }

cli=$(awk '$1 == "CLI" { print $2; exit }' "$DIR/BUILDINFO" 2>/dev/null || true)
cli_zip_sum=$(awk '$1 == "CLI" { print $3; exit }' "$DIR/BUILDINFO" 2>/dev/null || true)
commit=$(awk '$1 == "GUI" { print $3; exit }' "$DIR/BUILDINFO" 2>/dev/null || true)
[ -n "$cli" ] || cli=$(tr -d '[:space:]' < vendor/cyberghost-cli/version 2>/dev/null || echo unknown)
[ -n "$commit" ] || commit=$(git rev-parse HEAD)

prev=$(git tag --list 'v[0-9]*' --sort=-v:refname | grep -vx "v$V" |
	while read -r t; do
		if [ "$(printf '%s\n%s\n' "${t#v}" "$V" | sort -V | head -n1)" = "${t#v}" ]; then echo "$t"; break; fi
	done)

APPIMAGE="CyberGhost_VPN-$V-x86_64.AppImage"
DEB="cyberghost-vpn-gui_${V}_amd64.deb"
RPM="cyberghost-vpn-gui-$V-1.x86_64.rpm"
ARCH="cyberghost-vpn-gui-$V-1-x86_64.pkg.tar.zst"
RUN="CyberGhost_VPN-$V-linux-x86_64-setup.run"
TAR="cyberghost-vpn-gui-$V-linux-x86_64.tar.gz"

cat <<EOF
**CyberGhost VPN for Linux** is a desktop app for CyberGhost VPN, modeled on the official
Windows and macOS clients. It bundles the official CyberGhost Linux CLI $cli, so there is
nothing else to download: WireGuard® and OpenVPN, a server browser with streaming and
torrenting servers, an nftables kill switch with IPv6 leak protection, smart rules, a tray
icon and notifications.

> Unofficial project. CyberGhost is a trademark of its owner. You need a CyberGhost VPN
> subscription.

## What's changed

$changes
EOF
if [ -n "$prev" ] && [ -n "$REPO" ]; then
	printf '\n**Full changelog**: https://github.com/%s/compare/%s...v%s\n' "$REPO" "$prev" "$V"
fi

cat <<EOF

## Downloads

| File | For |
|---|---|
| \`$RUN\` | Universal installer: picks the right package for your distribution, or falls back to the AppImage |
| \`$APPIMAGE\` | Any distribution. Runs without installing; the first run does a one-time system setup |
| \`$DEB\` | Debian 12+, Ubuntu 22.04+, Linux Mint, Pop!_OS, … |
| \`$RPM\` | Fedora, RHEL/Alma/Rocky 9 (EPEL), … |
| \`$ARCH\` | Arch Linux, Manjaro, EndeavourOS |
| \`$TAR\` | The same packages plus \`install.sh\`, as a plain archive |

x86_64 only, glibc 2.35 or newer (Ubuntu 22.04 and every current Fedora, Debian, Arch or
openSUSE release).

## Install

\`\`\`bash
# Universal installer (asks for your password)
chmod +x $RUN && ./$RUN

# Or a package
sudo apt install ./$DEB         # Debian / Ubuntu
sudo dnf install ./$RPM       # Fedora
sudo pacman -U $ARCH   # Arch

# Or the AppImage
chmod +x $APPIMAGE && ./$APPIMAGE
\`\`\`

The packages pull in \`openvpn\`, \`wireguard-tools\`, \`nftables\` and \`polkit\`. Then open
the app and log in with your CyberGhost username and password.

## Build

- Built from commit \`$commit\` in an Ubuntu 22.04 container.
- Bundled CyberGhost Linux CLI $cli${cli_zip_sum:+ (official zip SHA-256 \`$cli_zip_sum\`)}.
EOF
if [ -s "$DIR/SHA256SUMS" ]; then
	printf '\n### SHA-256\n\n```\n%s\n```\n' "$(cat "$DIR/SHA256SUMS")"
fi
