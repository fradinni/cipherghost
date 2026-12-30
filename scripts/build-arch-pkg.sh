#!/bin/bash
# Turns Tauri's pacman bundle (PKGBUILD + tarball) into a real Arch package
# (.pkg.tar.zst) by running makepkg inside an archlinux container.
set -euo pipefail
cd "$(dirname "$0")/.."
ROOT=$PWD
TARGET_DIR=${CARGO_TARGET_DIR:-$ROOT/build/target-container}
SRC="$TARGET_DIR/release/bundle/pacman"
VERSION=$(node -p "require('./package.json').version")
ENGINE=${CONTAINER_ENGINE:-$(command -v podman || command -v docker || true)}

[ -f "$SRC/PKGBUILD" ] || { echo "no pacman bundle in $SRC" >&2; exit 1; }
if [ -z "$ENGINE" ]; then
	echo "podman/docker not found: skipping the Arch package" >&2
	exit 0
fi

WORK=$ROOT/build/archpkg
# left over by an interrupted build: files of the container's build user map
# to a sub-UID on the host with rootless podman
rm -rf "$WORK" 2>/dev/null || "$ENGINE" unshare rm -rf "$WORK" 2>/dev/null || true
mkdir -p "$WORK"
cp "$SRC"/PKGBUILD "$SRC"/*.install "$SRC"/*.tar.gz "$WORK"/

# makepkg refuses to run as root: build as an unprivileged user, then give
# the files back to the owner of the mount (the host user, also with rootful
# docker), even when the build fails.
# shellcheck disable=SC2016 # expanded by the container's shell
"$ENGINE" run --rm -v "$WORK":/pkg:Z docker.io/library/archlinux:latest bash -euc '
	owner=$(stat -c %u:%g /pkg)
	trap "chown -R $owner /pkg" EXIT
	pacman -Sy --noconfirm --needed fakeroot binutils >/dev/null
	useradd -m builder
	chown -R builder: /pkg
	su builder -c "cd /pkg && PKGEXT=.pkg.tar.zst makepkg -f --nodeps --noconfirm"
'
pkg=$(find "$WORK" -maxdepth 1 -name '*.pkg.tar.zst' | sort -V | tail -n1)
[ -n "$pkg" ] || { echo "makepkg produced no package" >&2; exit 1; }
mkdir -p release
cp -f "$pkg" "release/cyberghost-vpn-gui-${VERSION}-1-x86_64.pkg.tar.zst"
echo "  cyberghost-vpn-gui-${VERSION}-1-x86_64.pkg.tar.zst"
