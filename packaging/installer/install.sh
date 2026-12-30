#!/bin/bash
#
# CyberGhost VPN for Linux - universal installer.
#
# Installs the package that matches this distribution (deb, rpm or pacman).
# On other distributions it installs the AppImage system-wide and runs its
# system setup. The package manager pulls in OpenVPN, WireGuard tools and
# nftables; the bundled CyberGhost CLI is installed to /usr/local/cyberghost.
#
#   sudo ./install.sh              install
#   sudo ./install.sh --appimage   force the AppImage installation
#   sudo ./install.sh --uninstall  remove the application
set -euo pipefail

DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
APP=cyberghost-vpn-gui
OPT=/opt/$APP

say() { printf '\033[1;33m==>\033[0m %s\n' "$*"; }
die() { printf '\033[1;31merror:\033[0m %s\n' "$*" >&2; exit 1; }

if [ "$(id -u)" -ne 0 ]; then
	if command -v sudo >/dev/null 2>&1; then
		exec sudo -E bash "$0" "$@"
	elif command -v pkexec >/dev/null 2>&1; then
		exec pkexec bash "$0" "$@"
	fi
	die "please run this installer as root"
fi

[ "$(uname -m)" = "x86_64" ] || die "only x86_64 is supported (the CyberGhost CLI is x86_64 only)"

family=""
if [ -r /etc/os-release ]; then
	# shellcheck disable=SC1091
	. /etc/os-release
	case " ${ID:-} ${ID_LIKE:-} " in
		*" debian "*|*" ubuntu "*) family=debian ;;
		*" fedora "*|*" rhel "*|*" centos "*) family=rhel ;;
		*" arch "*) family=arch ;;
		*" suse "*|*" opensuse "*) family=suse ;;
	esac
fi

pkg() { ls "$DIR"/$1 2>/dev/null | head -n1; }

install_appimage() {
	local image
	image=$(pkg 'CyberGhost_VPN-*.AppImage')
	[ -n "$image" ] || die "AppImage not found next to the installer"
	say "Installing the AppImage to $OPT"
	mkdir -p "$OPT"
	install -m 0755 "$image" "$OPT/CyberGhost_VPN.AppImage"

	local tmp
	tmp=$(mktemp -d)
	(cd "$tmp" && "$OPT/CyberGhost_VPN.AppImage" --appimage-extract >/dev/null 2>&1) || die "cannot extract the AppImage"
	local root="$tmp/squashfs-root"

	install -Dm0644 "$root/usr/share/icons/hicolor/128x128/apps/$APP.png" "/usr/share/icons/hicolor/128x128/apps/$APP.png" 2>/dev/null || true
	install -Dm0644 "$root/usr/share/icons/hicolor/256x256@2/apps/$APP.png" "/usr/share/icons/hicolor/256x256@2/apps/$APP.png" 2>/dev/null || true
	cat > /usr/share/applications/$APP.desktop <<EOF
[Desktop Entry]
Type=Application
Name=CyberGhost VPN
GenericName=VPN Client
Comment=CyberGhost VPN desktop client for Linux
Exec=$OPT/CyberGhost_VPN.AppImage %U
Icon=$APP
Terminal=false
Categories=Network;Security;
Keywords=vpn;cyberghost;wireguard;openvpn;privacy;
StartupWMClass=$APP
EOF
	ln -sf "$OPT/CyberGhost_VPN.AppImage" /usr/local/bin/$APP

	say "Installing system components (CyberGhost CLI, helper, dependencies)"
	local payload="$tmp/payload"
	mkdir -p "$payload"
	tar -xf "$root/usr/share/$APP/payload.tar" -C "$payload" || die "cannot unpack the system components"
	bash "$payload/system/system-setup.sh" install-all "$payload" | grep -v '^@@' || true
	rm -rf "$tmp"
	command -v update-desktop-database >/dev/null 2>&1 && update-desktop-database -q /usr/share/applications || true
	command -v gtk-update-icon-cache >/dev/null 2>&1 && gtk-update-icon-cache -q -t -f /usr/share/icons/hicolor || true
}

uninstall() {
	say "Removing CyberGhost VPN"
	case "$family" in
		debian) dpkg -s $APP >/dev/null 2>&1 && apt-get remove -y $APP || true ;;
		rhel) rpm -q $APP >/dev/null 2>&1 && dnf remove -y $APP || true ;;
		suse) rpm -q $APP >/dev/null 2>&1 && zypper --non-interactive remove $APP || true ;;
		arch) pacman -Q $APP >/dev/null 2>&1 && pacman -R --noconfirm $APP || true ;;
	esac
	if [ -d "$OPT" ]; then
		if [ -x /usr/libexec/$APP/system-setup.sh ]; then
			bash /usr/libexec/$APP/system-setup.sh uninstall-all | grep -v '^@@' || true
		fi
		rm -rf "$OPT" /usr/local/bin/$APP /usr/share/applications/$APP.desktop
	fi
	say "Done. Your CyberGhost login (~/.cyberghost) was kept."
}

mode=install
case "${1:-}" in
	--uninstall|-u) mode=uninstall ;;
	--appimage) mode=appimage ;;
	-h|--help)
		sed -n '2,13p' "$0" | sed 's/^# \{0,1\}//'
		exit 0 ;;
esac

if [ "$mode" = uninstall ]; then
	uninstall
	exit 0
fi

if [ "$mode" = appimage ]; then
	install_appimage
else
	case "$family" in
		debian)
			f=$(pkg "${APP}_*_amd64.deb"); [ -n "$f" ] || die "deb package missing"
			say "Installing $(basename "$f") with apt"
			export DEBIAN_FRONTEND=noninteractive
			apt-get update -q || true
			apt-get install -y "$f"
			;;
		rhel)
			f=$(pkg "${APP}-*.x86_64.rpm"); [ -n "$f" ] || die "rpm package missing"
			if [ "${ID:-}" != "fedora" ]; then
				say "Enabling EPEL (openvpn, wireguard-tools)"
				dnf install -y epel-release >/dev/null 2>&1 || true
			fi
			say "Installing $(basename "$f") with dnf"
			dnf install -y "$f"
			;;
		suse)
			f=$(pkg "${APP}-*.x86_64.rpm"); [ -n "$f" ] || die "rpm package missing"
			say "Installing $(basename "$f") with zypper"
			zypper --non-interactive install --allow-unsigned-rpm "$f"
			;;
		arch)
			f=$(pkg "${APP}-*-x86_64.pkg.tar.zst"); [ -n "$f" ] || die "pacman package missing"
			say "Installing $(basename "$f") with pacman"
			pacman -U --needed --noconfirm "$f"
			;;
		*)
			say "No native package for ${PRETTY_NAME:-this distribution}: using the AppImage"
			install_appimage
			;;
	esac
fi

say "CyberGhost VPN is installed. Start it from your application menu (or run '$APP')."
