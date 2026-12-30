#!/bin/sh
# Shared post-install logic for the deb, rpm and pacman packages.
LIB=/usr/lib/cyberghost-vpn-gui
LIBEXEC=/usr/libexec/cyberghost-vpn-gui

# Package payload must be root owned (the helper runs as root through polkit).
chown -R root:root "$LIB" "$LIBEXEC" 2>/dev/null || true
find "$LIB" -type d -exec chmod 755 {} + 2>/dev/null || true
find "$LIB" -type f -exec chmod 644 {} + 2>/dev/null || true
chmod 755 "$LIBEXEC" "$LIBEXEC/cyberghost-vpn-helper" \
	"$LIB/system/cyberghost-vpn-helper" "$LIB/system/system-setup.sh" 2>/dev/null || true
[ -f "$LIB/cli/cyberghostvpn" ] && chmod 755 "$LIB/cli/cyberghostvpn"
[ -f "$LIB/cli/update-systemd-resolved" ] && chmod 755 "$LIB/cli/update-systemd-resolved"
chmod 644 /usr/share/polkit-1/actions/org.cgvpn.gui.policy 2>/dev/null || true

# The package now owns the helper: forget a previous AppImage installation.
rm -f "$LIBEXEC/.installed-by-appimage" "$LIBEXEC/system-setup.sh"

# Install (or update) the bundled CyberGhost CLI engine in /usr/local/cyberghost.
if [ -x /bin/bash ] && [ -f "$LIB/system/system-setup.sh" ]; then
	/bin/bash "$LIB/system/system-setup.sh" install-cli "$LIB" | grep -v '^@@' || true
fi

command -v update-desktop-database >/dev/null 2>&1 && update-desktop-database -q /usr/share/applications 2>/dev/null || true
command -v gtk-update-icon-cache >/dev/null 2>&1 && gtk-update-icon-cache -q -t -f /usr/share/icons/hicolor 2>/dev/null || true
exit 0
