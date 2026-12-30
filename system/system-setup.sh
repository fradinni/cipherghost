#!/bin/bash
# cipherghost-setup-api=2
#
# System setup of CipherGhost.
#
# Installs (or removes) the system components the application needs:
#   - the VPN engine (official CLI) in /usr/local/cyberghost (bundled)
#   - the privileged helper in /usr/libexec/cipherghost
#   - the polkit policy that authorises the helper
#   - the distribution packages the CLI relies on (openvpn, wireguard-tools, ...)
#
# Used by the AppImage first-run setup (through pkexec) and by the deb/rpm/pacman
# package scripts (install-cli / remove-cli only; the package manager installs
# the rest).
#
# Usage: system-setup.sh <command> [payload-dir]
#   install-all <payload-dir>   dependencies + CLI + helper + polkit policy
#   install-packaged <payload-dir> dependencies + CLI (helper/policy owned by a package)
#   install-deps                distribution packages only
#   install-cli <payload-dir>   CLI engine only (<payload-dir>/cli)
#   install-helper <payload-dir> helper + polkit policy only
#   remove-cli                  disconnect the VPN, remove the CLI if this application installed it
#   uninstall-all               remove the AppImage components (helper, policy, CLI, integration)
#   uninstall                   remove the whole application (package or AppImage components)
#   status                      print the state of every component
#
# A payload directory that root does not own (the AppImage setup stages it in
# the desktop user's runtime directory) is copied to a root-only directory
# first, and the components are installed from that copy.

set -u

CLI_DIR="/usr/local/cyberghost"
CLI_LINK="/usr/bin/cyberghostvpn"
MARKER="$CLI_DIR/.installed-by-cipherghost"
HELPER_DIR="/usr/libexec/cipherghost"
HELPER="$HELPER_DIR/cipherghost-helper"
POLICY="/usr/share/polkit-1/actions/io.github.fradinni.cipherghost.policy"
APPIMAGE_MARKER="$HELPER_DIR/.installed-by-appimage"
RUN_DIR="/run/cipherghost"
LOG_DIR="/var/log/cyberghost"
STATE_DIR="/var/lib/cipherghost"
MANIFEST="$STATE_DIR/installed-files"
APPIMAGE_INSTALL="/opt/cipherghost"
APPIMAGE_FILE="$APPIMAGE_INSTALL/CipherGhost.AppImage"
SETUP_COPY=""

say() { printf '%s\n' "$*"; }
step() { printf '@@STEP %s\n' "$*"; }
fail() { printf '@@RESULT fail %s\n' "$*"; exit 1; }

require_root() {
	if [ "$(id -u)" -ne 0 ]; then
		fail "this command must run as root"
	fi
}

# package_owned PATH: true when a dpkg, rpm or pacman package owns PATH.
package_owned() {
	{
		{ command -v dpkg-query && dpkg-query -S "$1"; } ||
			{ command -v rpm && rpm -qf "$1"; } ||
			{ command -v pacman && pacman -Qqo "$1"; }
	} >/dev/null 2>&1
}

# package_installed: true when the cipherghost distribution package is installed.
package_installed() {
	if command -v dpkg-query >/dev/null 2>&1; then
		# shellcheck disable=SC2016 # dpkg-query format, not a shell variable
		case "$(dpkg-query -W -f='${Status}' cipherghost 2>/dev/null)" in
			*" installed") return 0 ;;
		esac
	fi
	if command -v rpm >/dev/null 2>&1 && rpm -q cipherghost >/dev/null 2>&1; then
		return 0
	fi
	if command -v pacman >/dev/null 2>&1 && pacman -Q cipherghost >/dev/null 2>&1; then
		return 0
	fi
	return 1
}

# manifest_allowed PATH: only paths this application creates outside packages
# may be recorded and removed by the uninstall manifest.
manifest_allowed() {
	local path=$1
	case "$path" in
		/*) ;;
		*) return 1 ;;
	esac
	[ "$path" != "/" ] || return 1
	case "/$path/" in
		*"/../"*|*"/./"*) return 1 ;;
	esac
	case "$path" in
		/usr/libexec/cipherghost|/usr/libexec/cipherghost/*|\
		/usr/local/cyberghost|/usr/local/cyberghost/*|\
		/usr/bin/cyberghostvpn|\
		/usr/local/bin/cipherghost|\
		/usr/share/polkit-1/actions/io.github.fradinni.cipherghost.policy|\
		/usr/share/applications/cipherghost.desktop|\
		/usr/share/icons/hicolor|\
		/usr/share/icons/hicolor/*|\
		/opt/cipherghost|/opt/cipherghost/*)
			return 0 ;;
	esac
	return 1
}

# manifest_record PATH...: records the paths created outside packages.
# Package installations do not use the manifest: their package manager owns
# and removes the files.
manifest_record() {
	local path
	for path in "$@"; do
		manifest_allowed "$path" || {
			say "warning: not recording unexpected path in the uninstall manifest: $path"
			continue
		}
		if package_owned "$path"; then
			continue
		fi
		mkdir -p "$STATE_DIR" || return 1
		chmod 755 "$STATE_DIR" || return 1
		if [ ! -f "$MANIFEST" ]; then
			: > "$MANIFEST" || return 1
			chmod 644 "$MANIFEST" || return 1
		fi
		if ! grep -qxF -- "$path" "$MANIFEST" 2>/dev/null; then
			printf '%s\n' "$path" >> "$MANIFEST" || return 1
		fi
	done
	return 0
}

# manifest_cleanup: removes the files and empty directories recorded in the
# manifest. Files owned by a package are never touched; directories are only
# removed with rmdir, so anything unexpected left inside is kept.
manifest_cleanup() {
	[ -f "$MANIFEST" ] || return 0
	local path rc=0
	while IFS= read -r path; do
		[ -n "$path" ] || continue
		if ! manifest_allowed "$path"; then
			say "warning: ignoring unexpected path in the uninstall manifest: $path"
			continue
		fi
		[ -L "$path" ] || [ -f "$path" ] || continue
		[ -d "$path" ] && [ ! -L "$path" ] && continue
		if package_owned "$path"; then
			continue
		fi
		rm -f -- "$path" || {
			say "warning: could not remove $path"
			rc=1
		}
	done < "$MANIFEST"
	while IFS= read -r path; do
		[ -n "$path" ] || continue
		manifest_allowed "$path" || continue
		[ -d "$path" ] && [ ! -L "$path" ] || continue
		package_owned "$path" && continue
		if ! rmdir -- "$path" 2>/dev/null && [ -d "$path" ]; then
			# Package files still present during a package removal, or a file
			# the user put there: leave the directory in place.
			say "kept $path (the directory is not empty)"
		fi
	done < <(sort -r "$MANIFEST")
	if [ "$rc" -eq 0 ]; then
		rm -f -- "$MANIFEST" || rc=1
		rmdir -- "$STATE_DIR" 2>/dev/null || true
	fi
	return "$rc"
}

# cleanup_legacy_appimage: removes the non-package files of installations made
# before the uninstall manifest existed (the .installed-by-appimage marker).
cleanup_legacy_appimage() {
	local icon desktop=/usr/share/applications/cipherghost.desktop
	if [ -f "$APPIMAGE_MARKER" ] && ! package_owned "$HELPER" && ! package_owned "$POLICY"; then
		step "Removing the privileged helper and polkit policy"
		rm -f "$POLICY" "$HELPER" "$HELPER_DIR/system-setup.sh" "$APPIMAGE_MARKER" || return 1
		rmdir "$HELPER_DIR" 2>/dev/null || true
	fi
	if { [ -e "$APPIMAGE_FILE" ] || [ -L "$APPIMAGE_FILE" ]; } && ! package_owned "$APPIMAGE_FILE"; then
		step "Removing the application menu entry"
		rm -f "$APPIMAGE_FILE" || return 1
	fi
	rmdir "$APPIMAGE_INSTALL" 2>/dev/null || true
	if { [ -f "$desktop" ] || [ -L "$desktop" ]; } && ! package_owned "$desktop"; then
		rm -f "$desktop" || return 1
	fi
	for icon in /usr/share/icons/hicolor/*/apps/cipherghost.png \
		/usr/share/icons/hicolor/scalable/apps/cipherghost.svg; do
		[ -L "$icon" ] || [ -f "$icon" ] || continue
		package_owned "$icon" && continue
		rm -f "$icon" || return 1
	done
	if [ -L /usr/local/bin/cipherghost ] &&
		[ "$(readlink /usr/local/bin/cipherghost)" = "$APPIMAGE_FILE" ] &&
		! package_owned /usr/local/bin/cipherghost; then
		rm -f /usr/local/bin/cipherghost || return 1
	fi
	return 0
}

# record_integration: records the menu entry, icons and /opt installation made
# by the universal installer's AppImage mode (when present).
record_integration() {
	local icon
	if [ -f "$APPIMAGE_FILE" ] && ! package_owned "$APPIMAGE_FILE"; then
		manifest_record "$APPIMAGE_FILE" "$APPIMAGE_INSTALL" || return 1
	fi
	[ -f /usr/share/applications/cipherghost.desktop ] &&
		! package_owned /usr/share/applications/cipherghost.desktop &&
		{ manifest_record /usr/share/applications/cipherghost.desktop || return 1; }
	if [ -L /usr/local/bin/cipherghost ] && [ "$(readlink /usr/local/bin/cipherghost)" = "$APPIMAGE_FILE" ]; then
		manifest_record /usr/local/bin/cipherghost || return 1
	fi
	for icon in /usr/share/icons/hicolor/*/apps/cipherghost.png \
		/usr/share/icons/hicolor/scalable/apps/cipherghost.svg; do
		[ -L "$icon" ] || [ -f "$icon" ] || continue
		package_owned "$icon" && continue
		manifest_record "$icon" || return 1
	done
	return 0
}

# ----------------------------------------------------------------- payload ---

# trusted DIR: DIR, everything in it and each of its parents belong to root,
# and nobody else can change them (a sticky directory such as /tmp is fine).
trusted() {
	local d found
	[ -d "$1" ] || return 1
	[ -L "$1" ] && return 1
	found=$(find "$1" \( ! -user 0 -o -perm /022 \) -print -quit 2>/dev/null) || return 1
	[ -z "$found" ] || return 1
	d=$(readlink -f "$1") || return 1
	while [ "$d" != / ]; do
		d=$(dirname "$d")
		[ "$(stat -c %u "$d")" = 0 ] || return 1
		[ -k "$d" ] || [ -z "$(find "$d" -maxdepth 0 -perm /022)" ] || return 1
	done
}

# secure_payload DIR: sets $payload to DIR when root owns it, otherwise to a
# root-only copy of it (removed on exit), so that no other process can change
# the files while they are being installed.
secure_payload() {
	local src=$1 odd
	[ -d "$src" ] || fail "payload directory $src not found"
	if trusted "$src"; then
		payload=$src
		return 0
	fi
	odd=$(find "$src" \( \( ! -type f ! -type d \) -o \( -type f -links +1 \) \) -print -quit 2>/dev/null) ||
		fail "cannot read the setup files in $src"
	[ -z "$odd" ] || fail "the setup files contain a symbolic link, a hard link or a special file ($odd); refusing to install them"
	SETUP_COPY=$(mktemp -d /run/cipherghost-setup.XXXXXX 2>/dev/null || mktemp -d /tmp/cipherghost-setup.XXXXXX) ||
		fail "cannot create a temporary directory"
	trap 'rm -rf "$SETUP_COPY"' EXIT
	# inside the root-only (0700) directory, whatever modes cp gives the copy
	cp -a --no-preserve=ownership "$src" "$SETUP_COPY/payload" || fail "cannot copy the setup files"
	chown -R root:root "$SETUP_COPY" || fail "cannot secure the setup files"
	chmod -R go-w "$SETUP_COPY" || fail "cannot secure the setup files"
	odd=$(find "$SETUP_COPY" ! -type f ! -type d -print -quit)
	[ -z "$odd" ] || fail "the setup files changed while they were copied; refusing to install them"
	payload=$SETUP_COPY/payload
}

# ------------------------------------------------------------------ distro ---

detect_family() {
	family=""
	os_id=""
	os_like=""
	if [ -r /etc/os-release ]; then
		# read in subshells: os-release must not set variables in root's shell
		# shellcheck disable=SC1091
		os_id=$(. /etc/os-release >/dev/null 2>&1; printf '%s' "${ID:-}")
		# shellcheck disable=SC1091
		os_like=$(. /etc/os-release >/dev/null 2>&1; printf '%s' "${ID_LIKE:-}")
		case " $os_id $os_like " in
			*" debian "*|*" ubuntu "*) family="debian" ;;
			*" fedora "*|*" rhel "*|*" centos "*) family="rhel" ;;
			*" arch "*) family="arch" ;;
			*" suse "*|*" opensuse "*|*" sles "*) family="suse" ;;
		esac
	fi
	if [ -z "$family" ]; then
		command -v apt-get >/dev/null 2>&1 && family="debian"
		command -v dnf >/dev/null 2>&1 && family="rhel"
		command -v pacman >/dev/null 2>&1 && family="arch"
		command -v zypper >/dev/null 2>&1 && family="suse"
	fi
}

have() { command -v "$1" >/dev/null 2>&1 || [ -x "/usr/sbin/$1" ] || [ -x "/sbin/$1" ]; }

missing_packages() {
	missing=()
	case "$family" in
		debian)
			have openvpn || missing+=(openvpn)
			have wg-quick || missing+=(wireguard-tools)
			have nft || missing+=(nftables)
			have openssl || missing+=(openssl)
			have ip || missing+=(iproute2)
			have pkexec || missing+=(pkexec)
			;;
		rhel)
			have openvpn || missing+=(openvpn)
			have wg-quick || missing+=(wireguard-tools)
			have nft || missing+=(nftables)
			have openssl || missing+=(openssl)
			have ip || missing+=(iproute)
			have pkexec || missing+=(polkit)
			;;
		arch)
			have openvpn || missing+=(openvpn)
			have wg-quick || missing+=(wireguard-tools)
			have nft || missing+=(nftables)
			have openssl || missing+=(openssl)
			have ip || missing+=(iproute2)
			have pkexec || missing+=(polkit)
			;;
		suse)
			have openvpn || missing+=(openvpn)
			have wg-quick || missing+=(wireguard-tools)
			have nft || missing+=(nftables)
			have openssl || missing+=(openssl)
			have ip || missing+=(iproute2)
			have pkexec || missing+=(polkit)
			;;
	esac
}

install_deps() {
	detect_family
	if [ -z "$family" ]; then
		say "Unknown distribution: please install openvpn, wireguard-tools and nftables manually."
		return 0
	fi
	missing_packages
	if [ "${#missing[@]}" -eq 0 ]; then
		say "All required packages are already installed."
		return 0
	fi
	case "$family" in
		debian)
			step "Installing ${missing[*]}"
			export DEBIAN_FRONTEND=noninteractive NEEDRESTART_MODE=a
			apt-get update -q || true
			# wireguard-tools pulls the kernel module on older releases
			apt-get install -y -q "${missing[@]}" || return 1
			;;
		rhel)
			if [ "$os_id" != "fedora" ] && ! rpm -q epel-release >/dev/null 2>&1; then
				step "Enabling EPEL (openvpn, wireguard-tools)"
				dnf install -y epel-release >/dev/null 2>&1 ||
					say "warning: EPEL could not be enabled; openvpn and wireguard-tools may be unavailable."
			fi
			step "Installing ${missing[*]}"
			dnf install -y "${missing[@]}" || return 1
			;;
		arch)
			step "Installing ${missing[*]}"
			pacman -S --needed --noconfirm "${missing[@]}" || return 1
			;;
		suse)
			step "Installing ${missing[*]}"
			zypper --non-interactive install "${missing[@]}" || return 1
			;;
	esac
	return 0
}

# --------------------------------------------------------------------- VPN ---

# true when a tunnel of the CLI is up: its WireGuard interface, or an OpenVPN
# process running on the CLI's configuration.
cli_tunnel_up() {
	local p comm
	[ -e /sys/class/net/cyberghost ] && return 0
	for p in /proc/[0-9]*; do
		comm=""
		read -r comm < "$p/comm" 2>/dev/null || continue
		[ "$comm" = openvpn ] || continue
		case "$(tr '\0' ' ' < "$p/cmdline" 2>/dev/null)" in
			*"$CLI_DIR/openvpn"*) return 0 ;;
		esac
	done
	return 1
}

# stop_vpn: disconnects a tunnel of the CLI (and nothing else), removes the
# kill switch and the IPv6 guard and repairs DNS. The
# helper does all of this when root runs it directly (maintenance mode). The
# CLI's --stop ends every OpenVPN process and WireGuard interface on the
# system, so it is only a fallback for a tunnel of the CLI when the helper is
# missing. Only used when the application is removed.
stop_vpn() {
	local t
	if cli_tunnel_up; then
		step "Disconnecting the VPN"
	fi
	if [ -x "$HELPER" ]; then
		if ! env -u PKEXEC_UID -u SUDO_UID -u SUDO_GID -u SUDO_USER timeout 180 "$HELPER" disconnect >/dev/null 2>&1; then
			if cli_tunnel_up; then
				say "warning: the privileged helper could not disconnect the VPN."
			fi
		fi
	elif [ -x "$CLI_DIR/cyberghostvpn" ] && cli_tunnel_up; then
		USER=root timeout 180 "$CLI_DIR/cyberghostvpn" --stop >/dev/null 2>&1 || true
	fi
	if cli_tunnel_up; then
		say "error: a VPN tunnel is still active; keeping the VPN engine and kill switch state."
		return 1
	fi
	if have nft; then
		for t in cipherghost_killswitch cipherghost_v6guard; do
			nft delete table inet "$t" >/dev/null 2>&1 || true
		done
	fi
	rm -rf "$RUN_DIR" || return 1
	return 0
}

# --------------------------------------------------------------------- CLI ---

version_gt() {
	# true when $1 > $2
	[ "$1" != "$2" ] && [ "$(printf '%s\n%s\n' "$1" "$2" | sort -V | tail -n1)" = "$1" ]
}

# Same permission model as the official installer, applied without ever
# widening openvpn/ (per-device keys): it is locked first and left out of the
# 755/644 passes.
fix_cli_permissions() {
	chmod 700 "$CLI_DIR/openvpn" || return 1
	chmod -R go-rwx "$CLI_DIR/openvpn" || return 1
	chown -R root:root "$CLI_DIR" || return 1
	find "$CLI_DIR" -path "$CLI_DIR/openvpn" -prune -o -type d -exec chmod 755 {} + || return 1
	find "$CLI_DIR" -path "$CLI_DIR/openvpn" -prune -o -type f -exec chmod 644 {} + || return 1
	chmod 755 "$CLI_DIR/cyberghostvpn" || return 1
	if [ -f "$CLI_DIR/update-systemd-resolved" ]; then
		chmod 755 "$CLI_DIR/update-systemd-resolved" || return 1
	fi
}

install_cli() {
	local src="$1/cli" f mode
	if [ ! -x "$src/cyberghostvpn" ]; then
		say "No bundled VPN engine (official CLI) found in $src; skipping."
		return 0
	fi
	local bundled installed=""
	bundled="$(tr -d '[:space:]' < "$src/version" 2>/dev/null)"
	[ -n "$bundled" ] || bundled=0
	if [ -f "$CLI_DIR/version" ]; then
		installed="$(tr -d '[:space:]' < "$CLI_DIR/version" 2>/dev/null)"
	fi

	if [ -x "$CLI_DIR/cyberghostvpn" ] && [ -n "$installed" ] && ! version_gt "$bundled" "$installed"; then
		say "VPN engine (official CLI) $installed is already installed."
	else
		step "Installing the VPN engine (official CLI) $bundled"
		if [ -L "$CLI_DIR" ] || { [ -e "$CLI_DIR" ] && [ ! -d "$CLI_DIR" ]; }; then
			rm -f "$CLI_DIR" || return 1
		fi
		local fresh=0
		[ -d "$CLI_DIR" ] || fresh=1
		mkdir -p "$CLI_DIR/openvpn" "$CLI_DIR/wireguard" || return 1
		chmod 700 "$CLI_DIR/openvpn" || return 1
		# copy program files; keep the per-device certificates in openvpn/
		for f in cyberghostvpn version changelog readME.txt update-systemd-resolved; do
			[ -e "$src/$f" ] || continue
			case "$f" in
				cyberghostvpn|update-systemd-resolved) mode=0755 ;;
				*) mode=0644 ;;
			esac
			install -o root -g root -m "$mode" "$src/$f" "$CLI_DIR/$f.new" || return 1
			mv -f "$CLI_DIR/$f.new" "$CLI_DIR/$f" || return 1
		done
		if [ -f "$src/openvpn/ca.crt" ]; then
			install -o root -g root -m 0600 "$src/openvpn/ca.crt" "$CLI_DIR/openvpn/ca.crt" || return 1
		fi
		if [ -f "$src/wireguard/ca.crt" ]; then
			install -o root -g root -m 0644 "$src/wireguard/ca.crt" "$CLI_DIR/wireguard/ca.crt" || return 1
		fi
		if [ "$fresh" -eq 1 ] || [ -f "$MARKER" ]; then
			printf '%s\n' "$bundled" > "$MARKER" || return 1
		fi
	fi

	fix_cli_permissions || return 1

	if [ -L "$CLI_LINK" ] || [ ! -e "$CLI_LINK" ]; then
		ln -sfn "$CLI_DIR/cyberghostvpn" "$CLI_LINK" || return 1
	fi
	if [ -f "$MARKER" ] && ! package_owned "$HELPER" && ! package_owned "$POLICY" && ! package_installed; then
		manifest_record "$CLI_DIR" "$CLI_LINK" || return 1
	fi
	return 0
}

remove_cli() {
	if [ ! -f "$MARKER" ]; then
		say "The VPN engine (official CLI) was not installed by this application; leaving it in place."
		return 0
	fi
	stop_vpn || return 1
	step "Removing the VPN engine (official CLI)"
	if [ -L "$CLI_LINK" ] && [ "$(readlink "$CLI_LINK")" = "$CLI_DIR/cyberghostvpn" ]; then
		rm -f "$CLI_LINK" || return 1
	fi
	rm -rf "$CLI_DIR" "$LOG_DIR" || return 1
}

# ------------------------------------------------------------------ helper ---

install_helper() {
	local src="$1/system"
	if package_owned "$HELPER" || package_owned "$POLICY"; then
		say "The helper and the polkit policy belong to an installed package; keeping them."
		record_integration || return 1
		return 0
	fi
	[ -f "$src/cipherghost-helper" ] || { say "Helper not found in $src"; return 1; }
	[ -f "$src/io.github.fradinni.cipherghost.policy" ] || { say "Polkit policy not found in $src"; return 1; }
	step "Installing the privileged helper and polkit policy"
	mkdir -p "$HELPER_DIR" /usr/share/polkit-1/actions || return 1
	install -o root -g root -m 0755 "$src/cipherghost-helper" "$HELPER.new" || return 1
	mv -f "$HELPER.new" "$HELPER" || return 1
	install -o root -g root -m 0644 "$src/io.github.fradinni.cipherghost.policy" "$POLICY" || return 1
	if [ -f "$src/system-setup.sh" ]; then
		install -o root -g root -m 0755 "$src/system-setup.sh" "$HELPER_DIR/system-setup.sh" || return 1
	fi
	date +%s > "$APPIMAGE_MARKER" || return 1
	manifest_record "$HELPER" "$POLICY" "$HELPER_DIR" "$APPIMAGE_MARKER" || return 1
	if [ -f "$HELPER_DIR/system-setup.sh" ]; then
		manifest_record "$HELPER_DIR/system-setup.sh" || return 1
	fi
	record_integration || return 1
}

# remove_package: removes the distribution package through its package manager.
remove_package() {
	detect_family
	step "Removing the CipherGhost package"
	case "$family" in
		debian)
			DEBIAN_FRONTEND=noninteractive apt-get remove -y cipherghost || return 1
			;;
		rhel)
			dnf remove -y --noautoremove cipherghost || return 1
			;;
		arch)
			pacman -R --noconfirm cipherghost || return 1
			;;
		suse)
			# openSUSE/zypper is not supported or tested yet; best effort only.
			zypper --non-interactive remove cipherghost || return 1
			;;
		*)
			say "Remove the cipherghost package with your package manager."
			return 1
			;;
	esac
}

uninstall_all() {
	if package_owned "$HELPER" || package_owned "$POLICY" || package_installed; then
		say "The helper and the polkit policy belong to an installed package; remove it with your package manager."
		stop_vpn || return 1
		return 0
	fi
	stop_vpn || return 1
	remove_cli || return 1
	if [ -f "$MANIFEST" ]; then
		step "Removing application files"
		manifest_cleanup || return 1
	fi
	cleanup_legacy_appimage || return 1
	return 0
}

# uninstall: removes the whole application. For a distribution package the
# package manager removes the package files; the AppImage files are removed
# from the manifest. The VPN is disconnected and runtime state and logs are
# cleaned in both cases.
uninstall_full() {
	local was_packaged=0
	stop_vpn || return 1
	if package_owned "$HELPER" || package_owned "$POLICY" || package_installed; then
		was_packaged=1
		remove_package || return 1
	fi
	stop_vpn || return 1
	remove_cli || return 1
	if [ -f "$MANIFEST" ]; then
		if [ "$was_packaged" -eq 0 ]; then
			step "Removing application files"
		fi
		manifest_cleanup || return 1
	fi
	cleanup_legacy_appimage || return 1
	return 0
}

status() {
	detect_family
	missing_packages
	printf 'family=%s\n' "${family:-unknown}"
	printf 'missing=%s\n' "${missing[*]:-}"
	printf 'cli=%s\n' "$( [ -x "$CLI_DIR/cyberghostvpn" ] && cat "$CLI_DIR/version" 2>/dev/null || echo none)"
	printf 'helper=%s\n' "$( [ -x "$HELPER" ] && echo yes || echo no)"
	printf 'policy=%s\n' "$( [ -f "$POLICY" ] && echo yes || echo no)"
}

# -------------------------------------------------------------------- main ---

cmd="${1:-status}"
payload="${2:-}"

# need_payload: root, a payload directory, and a root-owned view of it.
need_payload() {
	require_root
	[ -n "$payload" ] || fail "missing payload directory"
	secure_payload "$payload"
}

case "$cmd" in
	install-all)
		need_payload
		step "Checking required packages"
		install_deps || fail "the required packages could not be installed (see the log above)"
		install_cli "$payload" || fail "the VPN engine (official CLI) could not be installed"
		install_helper "$payload" || fail "the helper could not be installed"
		printf '@@RESULT ok\n'
		;;
	install-packaged)
		need_payload
		step "Checking required packages"
		install_deps || fail "the required packages could not be installed (see the log above)"
		install_cli "$payload" || fail "the VPN engine (official CLI) could not be installed"
		printf '@@RESULT ok\n'
		;;
	install-deps)
		require_root
		install_deps || fail "the required packages could not be installed"
		printf '@@RESULT ok\n'
		;;
	install-cli)
		need_payload
		install_cli "$payload" || fail "the VPN engine (official CLI) could not be installed"
		printf '@@RESULT ok\n'
		;;
	install-helper)
		need_payload
		install_helper "$payload" || fail "the helper could not be installed"
		printf '@@RESULT ok\n'
		;;
	remove-cli)
		require_root
		stop_vpn || fail "the VPN could not be disconnected"
		remove_cli || fail "the VPN engine (official CLI) could not be removed"
		manifest_cleanup || fail "the leftover application files could not be removed"
		cleanup_legacy_appimage || fail "the leftover application files could not be removed"
		printf '@@RESULT ok\n'
		;;
	uninstall-all)
		require_root
		uninstall_all || fail "the system components could not be removed"
		printf '@@RESULT ok\n'
		;;
	uninstall)
		require_root
		uninstall_full || fail "the application could not be removed"
		printf '@@RESULT ok\n'
		;;
	status)
		status
		;;
	*)
		say "Usage: $0 install-all|install-packaged|install-deps|install-cli|install-helper|remove-cli|uninstall-all|uninstall|status [payload-dir]"
		exit 2
		;;
esac
