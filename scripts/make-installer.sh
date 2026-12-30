#!/bin/bash
# Creates release/CyberGhost_VPN-<version>-linux-x86_64-setup.run, a
# self-extracting installer that contains every package and install.sh.
set -euo pipefail
cd "$(dirname "$0")/.."
VERSION=${1:-$(node -p "require('./package.json').version")}
OUT=release
NAME="CyberGhost_VPN-${VERSION}-linux-x86_64-setup.run"

stage=$(mktemp -d)
trap 'rm -rf "$stage"' EXIT
mkdir -p "$stage/cyberghost-vpn-gui-$VERSION"
S="$stage/cyberghost-vpn-gui-$VERSION"
found=0
for f in "$OUT"/*.deb "$OUT"/*.rpm "$OUT"/*.pkg.tar.zst "$OUT"/*.AppImage; do
	[ -f "$f" ] || continue
	cp "$f" "$S/"
	found=1
done
[ "$found" = 1 ] || { echo "no packages in $OUT; build them first" >&2; exit 1; }
install -m 0755 packaging/installer/install.sh "$S/install.sh"
cp README.md "$S/README.md" 2>/dev/null || true

# Plain tarball for people who prefer to inspect before installing.
tar -C "$stage" -czf "$OUT/cyberghost-vpn-gui-${VERSION}-linux-x86_64.tar.gz" "cyberghost-vpn-gui-$VERSION"

cat > "$OUT/$NAME" <<'HEADER'
#!/bin/bash
# CyberGhost VPN for Linux - self-extracting installer.
#   ./CyberGhost_VPN-*-setup.run [--appimage | --uninstall]
set -e
echo "CyberGhost VPN for Linux installer"
TMP=$(mktemp -d)
trap 'rm -rf "$TMP"' EXIT
ARCHIVE=$(awk '/^__ARCHIVE_BELOW__$/ {print NR + 1; exit 0; }' "$0")
tail -n +"$ARCHIVE" "$0" | tar -xz -C "$TMP"
DIR=$(ls -d "$TMP"/cyberghost-vpn-gui-*)
if [ "$(id -u)" -ne 0 ]; then
	if command -v sudo >/dev/null 2>&1; then
		sudo -E bash "$DIR/install.sh" "$@"
	else
		pkexec bash "$DIR/install.sh" "$@"
	fi
else
	bash "$DIR/install.sh" "$@"
fi
exit $?
__ARCHIVE_BELOW__
HEADER
tar -C "$stage" -cz "cyberghost-vpn-gui-$VERSION" >> "$OUT/$NAME"
chmod +x "$OUT/$NAME"
echo "  $NAME"
echo "  cyberghost-vpn-gui-${VERSION}-linux-x86_64.tar.gz"
