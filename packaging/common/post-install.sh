#!/bin/sh
# Shared post-install logic for the deb, rpm and pacman packages.
LIB=/usr/lib/cyberghost-vpn-gui
LIBEXEC=/usr/libexec/cyberghost-vpn-gui

# The package now owns the helper: forget a previous AppImage installation.
rm -f "$LIBEXEC/.installed-by-appimage" "$LIBEXEC/system-setup.sh"

# Install (or update) the bundled CyberGhost CLI engine in /usr/local/cyberghost.
if [ -x /bin/bash ] && [ -f "$LIB/system/system-setup.sh" ]; then
	/bin/bash "$LIB/system/system-setup.sh" install-cli "$LIB" |
		sed -e 's/^@@STEP /  -> /' -e 's/^@@RESULT fail /warning: /' -e '/^@@/d' || true
fi

command -v update-desktop-database >/dev/null 2>&1 && update-desktop-database -q /usr/share/applications 2>/dev/null || true
command -v gtk-update-icon-cache >/dev/null 2>&1 && gtk-update-icon-cache -q -t -f /usr/share/icons/hicolor 2>/dev/null || true
exit 0
