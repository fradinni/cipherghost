#!/bin/bash
#
# CipherGhost - A CyberGhost VPN client for Linux - universal installer.
#
# Installs the package that matches this distribution (deb, rpm or pacman).
# On other distributions it installs the AppImage system-wide and runs its
# system setup. The package manager pulls in OpenVPN, WireGuard tools and
# nftables; the bundled official CLI is installed to /usr/local/cyberghost.
#
#   sudo ./install.sh              install
#   sudo ./install.sh --appimage   force the AppImage installation
#   sudo ./install.sh --uninstall  remove the application
set -euo pipefail

DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
SELF="$DIR/$(basename "${BASH_SOURCE[0]}")"
APP=cipherghost
OPT=/opt/$APP
IMAGE=CipherGhost.AppImage
ICONS=/usr/share/icons/hicolor
tmp=""

say() { printf '\033[1;33m==>\033[0m %s\n' "$*"; }
die() { printf '\033[1;31merror:\033[0m %s\n' "$*" >&2; exit 1; }
usage() { sed -n '3,12p' "$SELF" | sed 's/^# \{0,1\}//'; }

mode=install
case "${1:-}" in
	"") ;;
	--uninstall|-u) mode=uninstall ;;
	--appimage) mode=appimage ;;
	-h|--help) usage; exit 0 ;;
	*) usage >&2; die "unknown option: $1" ;;
esac

if [ "$(id -u)" -ne 0 ]; then
	if command -v sudo >/dev/null 2>&1; then
		exec sudo bash "$SELF" "$@"
	elif command -v pkexec >/dev/null 2>&1; then
		exec pkexec bash "$SELF" "$@"
	fi
	die "please run this installer as root"
fi

[ "$(uname -m)" = "x86_64" ] || die "only x86_64 is supported (the official CLI is x86_64 only)"

trap '[ -z "$tmp" ] || rm -rf "$tmp"' EXIT

os_id="" os_like="" os_name=""
if [ -r /etc/os-release ]; then
	# read in subshells: os-release must not set variables in this shell
	# shellcheck disable=SC1091
	os_id=$(. /etc/os-release >/dev/null 2>&1; printf '%s' "${ID:-}")
	# shellcheck disable=SC1091
	os_like=$(. /etc/os-release >/dev/null 2>&1; printf '%s' "${ID_LIKE:-}")
	# shellcheck disable=SC1091
	os_name=$(. /etc/os-release >/dev/null 2>&1; printf '%s' "${PRETTY_NAME:-}")
fi
family=""
case " $os_id $os_like " in
	*" debian "*|*" ubuntu "*) family=debian ;;
	*" fedora "*|*" rhel "*|*" centos "*) family=rhel ;;
	*" arch "*) family=arch ;;
	*" suse "*|*" opensuse "*) family=suse ;;
esac

# pkg PATTERN: the newest file next to the installer that matches PATTERN.
pkg() { find "$DIR" -maxdepth 1 -type f -name "$1" | sort -V | tail -n1; }

# package_installed: true when the distribution package of the app is installed.
package_installed() {
	case "$family" in
		debian)
			# shellcheck disable=SC2016 # dpkg-query format, not a shell variable
			case "$(dpkg-query -W -f='${Status}' $APP 2>/dev/null)" in
				*" installed") return 0 ;;
			esac
			return 1 ;;
		rhel|suse) rpm -q $APP >/dev/null 2>&1 ;;
		arch) pacman -Q $APP >/dev/null 2>&1 ;;
		*) return 1 ;;
	esac
}

# setup_log: shows the progress of system-setup.sh (its @@ protocol lines).
setup_log() {
	local line
	while IFS= read -r line; do
		case "$line" in
			"@@STEP "*) printf '  -> %s\n' "${line#@@STEP }" ;;
			"@@RESULT fail"*) printf '\033[1;31merror:\033[0m %s\n' "${line#@@RESULT fail }" >&2 ;;
			@@*) ;;
			*) printf '%s\n' "$line" ;;
		esac
	done
}

# run_setup SCRIPT COMMAND [ARGS]: runs system-setup.sh, fails when it fails.
run_setup() { bash "$@" | setup_log; }

refresh_caches() {
	if command -v update-desktop-database >/dev/null 2>&1; then
		update-desktop-database -q /usr/share/applications || true
	fi
	if command -v gtk-update-icon-cache >/dev/null 2>&1; then
		gtk-update-icon-cache -q -t -f "$ICONS" || true
	fi
}

install_appimage() {
	local image root icon size payload
	image=$(pkg 'CipherGhost-*.AppImage')
	[ -n "$image" ] || die "AppImage not found next to the installer"
	say "Installing the AppImage to $OPT"
	mkdir -p "$OPT"
	install -m 0755 "$image" "$OPT/$IMAGE"

	tmp=$(mktemp -d)
	(cd "$tmp" && "$OPT/$IMAGE" --appimage-extract >/dev/null 2>&1) || die "cannot extract the AppImage"
	root="$tmp/squashfs-root"

	for icon in "$root$ICONS"/*/apps/"$APP.png" "$root$ICONS/scalable/apps/$APP.svg"; do
		[ -f "$icon" ] || continue
		size=$(basename "$(dirname "$(dirname "$icon")")")
		install -Dm0644 "$icon" "$ICONS/$size/apps/$(basename "$icon")"
	done
	cat > /usr/share/applications/$APP.desktop <<EOF
[Desktop Entry]
Type=Application
Name=CipherGhost
GenericName=VPN Client
Comment=A CyberGhost VPN client for Linux
Exec=$OPT/$IMAGE %U
Icon=$APP
Terminal=false
Categories=Network;Security;
Keywords=vpn;wireguard;openvpn;privacy;cipherghost;
StartupWMClass=$APP
EOF
	ln -sf "$OPT/$IMAGE" /usr/local/bin/$APP

	say "Installing system components (VPN engine, helper, dependencies)"
	payload="$tmp/payload"
	mkdir -p "$payload"
	tar --no-same-owner -xf "$root/usr/share/$APP/payload.tar" -C "$payload" || die "cannot unpack the system components"
	run_setup "$payload/system/system-setup.sh" install-all "$payload" ||
		die "the system components could not be installed (see the messages above)"
	rm -rf "$tmp"
	tmp=""
	refresh_caches
}

uninstall() {
	local script="" s
	say "Removing CipherGhost"
	for s in /usr/libexec/$APP/system-setup.sh /usr/lib/$APP/system/system-setup.sh; do
		if [ -f "$s" ]; then
			script=$s
			break
		fi
	done
	if [ -n "$script" ]; then
		run_setup "$script" uninstall || die "the application could not be removed (see the messages above)"
		refresh_caches
	else
		# Fallback for an incomplete installation without system-setup.sh.
		if package_installed; then
			case "$family" in
				debian) apt-get remove -y $APP ;;
				rhel) dnf remove -y $APP ;;
				suse) zypper --non-interactive remove $APP ;;
				arch) pacman -R --noconfirm $APP ;;
			esac || die "the $APP package could not be removed"
		fi
		if [ -d "$OPT" ]; then
			rm -rf "$OPT"
			[ -L /usr/local/bin/$APP ] && rm -f /usr/local/bin/$APP
			# the desktop entry and icons of the AppImage installation, unless a
			# package (installed again since) owns them now
			if ! package_installed; then
				rm -f /usr/share/applications/$APP.desktop "$ICONS"/*/apps/$APP.png "$ICONS"/scalable/apps/$APP.svg
				refresh_caches
			fi
		fi
		if [ -f /usr/local/cyberghost/.installed-by-cipherghost ]; then
			stop_fallback_cli
		fi
		rm -f /usr/share/polkit-1/actions/io.github.fradinni.cipherghost.policy
		if ! package_installed && [ -f /usr/libexec/$APP/.installed-by-appimage ]; then
			rm -rf /usr/libexec/$APP
		fi
		rm -rf /run/$APP /var/log/cyberghost /var/lib/cipherghost
	fi
	say "Done. Your VPN login (~/.cyberghost) was kept."
}

stop_fallback_cli() {
	if command -v nft >/dev/null 2>&1; then
		nft delete table inet cipherghost_killswitch >/dev/null 2>&1 || true
		nft delete table inet cipherghost_v6guard >/dev/null 2>&1 || true
	fi
	rm -f /usr/bin/cyberghostvpn
	rm -rf /usr/local/cyberghost
}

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
			if [ "$os_id" != "fedora" ] && ! rpm -q epel-release >/dev/null 2>&1; then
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
			# Files of an earlier AppImage setup belong to no package: pacman
			# refuses to replace them unless told to.
			overwrite=()
			for p in /usr/libexec/"$APP"/* /usr/share/polkit-1/actions/io.github.fradinni.cipherghost.policy \
				"/usr/share/applications/$APP.desktop" "$ICONS"/*/apps/"$APP".*; do
				if [ -e "$p" ] && ! pacman -Qqo "$p" >/dev/null 2>&1; then
					overwrite+=(--overwrite "$p")
				fi
			done
			say "Installing $(basename "$f") with pacman"
			pacman -U --needed --noconfirm ${overwrite[@]+"${overwrite[@]}"} "$f"
			;;
		*)
			say "No native package for ${os_name:-this distribution}: using the AppImage"
			install_appimage
			;;
	esac
fi

say "CipherGhost is installed. Start it from your application menu (or run '$APP')."
