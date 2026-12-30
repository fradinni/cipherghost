#!/bin/bash
# Creates release/CipherGhost-<version>-linux-x86_64-setup.run, a
# self-extracting installer that contains every package and install.sh, and
# the same files as a plain tar.gz.
set -euo pipefail
cd "$(dirname "$0")/.."
VERSION=${1:-$(node -p "require('./package.json').version")}
OUT=release
NAME="CipherGhost-${VERSION}-linux-x86_64-setup.run"
TARBALL="cipherghost-${VERSION}-linux-x86_64.tar.gz"
EPOCH=${SOURCE_DATE_EPOCH:-$(git log -1 --format=%ct 2>/dev/null || date +%s)}

stage=$(mktemp -d)
trap 'rm -rf "$stage"' EXIT
mkdir -p "$stage/cipherghost-$VERSION"
S="$stage/cipherghost-$VERSION"
found=0
for f in "$OUT"/*.deb "$OUT"/*.rpm "$OUT"/*.pkg.tar.zst "$OUT"/*.AppImage; do
	[ -f "$f" ] || continue
	cp "$f" "$S/"
	found=1
done
[ "$found" = 1 ] || { echo "no packages in $OUT; build them first" >&2; exit 1; }
install -m 0755 packaging/installer/install.sh "$S/install.sh"
cp README.md "$S/README.md" 2>/dev/null || true

# Plain tarball for people who prefer to inspect before installing; the .run
# carries the same bytes. Reproducible and root-owned.
tar -C "$stage" --sort=name --mtime="@$EPOCH" --owner=0 --group=0 --numeric-owner \
	-cf - "cipherghost-$VERSION" | gzip -n -9 > "$OUT/$TARBALL"
SUM=$(sha256sum "$OUT/$TARBALL" | cut -d' ' -f1)

{
	echo '#!/bin/bash'
	echo '# CipherGhost - A CyberGhost VPN client for Linux - self-extracting installer.'
	echo '#   ./CipherGhost-*-setup.run [--appimage | --uninstall | --help]'
	echo "SHA256=$SUM"
	cat <<'HEADER'
set -euo pipefail
case "${1:-}" in
	-h|--help)
		cat <<'EOF'
CipherGhost installer - A CyberGhost VPN client for Linux

Usage: ./CipherGhost-*-linux-x86_64-setup.run [option]
  (no option)   install the package for this distribution (deb, rpm or pacman),
                or the AppImage when there is none
  --appimage    install the AppImage system-wide instead
  --uninstall   remove the application
  --help        show this help
EOF
		exit 0 ;;
esac
echo "CipherGhost installer"
TMP=$(mktemp -d)
trap 'rm -rf "$TMP"' EXIT
LINE=$(awk '/^__ARCHIVE_BELOW__$/ { print NR + 1; exit 0 }' "$0")
tail -n +"$LINE" "$0" > "$TMP/archive.tar.gz"
if command -v sha256sum >/dev/null 2>&1; then
	if [ "$(sha256sum "$TMP/archive.tar.gz" | cut -d' ' -f1)" != "$SHA256" ]; then
		echo "error: this installer is damaged (checksum mismatch); download it again" >&2
		exit 1
	fi
else
	echo "warning: sha256sum not found, the installer cannot be verified" >&2
fi
tar -xzf "$TMP/archive.tar.gz" --no-same-owner -C "$TMP"
DIR=$(ls -d "$TMP"/cipherghost-*)
if [ "$(id -u)" -ne 0 ]; then
	if command -v sudo >/dev/null 2>&1; then
		sudo bash "$DIR/install.sh" "$@"
	else
		pkexec bash "$DIR/install.sh" "$@"
	fi
else
	bash "$DIR/install.sh" "$@"
fi
exit 0
__ARCHIVE_BELOW__
HEADER
	cat "$OUT/$TARBALL"
} > "$OUT/$NAME"
chmod +x "$OUT/$NAME"
echo "  $NAME"
echo "  $TARBALL"
