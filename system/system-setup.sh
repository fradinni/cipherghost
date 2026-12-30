#!/bin/bash
#
# System setup for the CyberGhost VPN Linux GUI.
#
# Installs (or removes) the system components the GUI needs:
#   - the CyberGhost CLI engine in /usr/local/cyberghost (bundled with the GUI)
#   - the privileged helper in /usr/libexec/cyberghost-vpn-gui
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
#   remove-cli                  remove the CLI if this GUI installed it
#   uninstall-all               remove helper, policy and CLI (if installed by the GUI)
#   status                      print the state of every component

set -u

CLI_DIR="/usr/local/cyberghost"
CLI_LINK="/usr/bin/cyberghostvpn"
MARKER="$CLI_DIR/.installed-by-cyberghost-vpn-gui"
HELPER_DIR="/usr/libexec/cyberghost-vpn-gui"
HELPER="$HELPER_DIR/cyberghost-vpn-helper"
POLICY="/usr/share/polkit-1/actions/org.cgvpn.gui.policy"
APPIMAGE_MARKER="$HELPER_DIR/.installed-by-appimage"

say() { printf '%s\n' "$*"; }
step() { printf '@@STEP %s\n' "$*"; }
fail() { printf '@@RESULT fail %s\n' "$*"; exit 1; }

require_root() {
	if [ "$(id -u)" -ne 0 ]; then
		fail "this command must run as root"
	fi
}

# ------------------------------------------------------------------ distro ---

detect_family() {
	family=""
	if [ -r /etc/os-release ]; then
		# shellcheck disable=SC1091
		. /etc/os-release
		case " ${ID:-} ${ID_LIKE:-} " in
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
	step "Installing ${missing[*]}"
	case "$family" in
		debian)
			export DEBIAN_FRONTEND=noninteractive NEEDRESTART_MODE=a
			apt-get update -q || true
			# wireguard-tools pulls the kernel module on older releases
			apt-get install -y -q "${missing[@]}" || return 1
			;;
		rhel)
			if [ "${ID:-}" != "fedora" ]; then
				dnf install -y epel-release >/dev/null 2>&1 || true
			fi
			dnf install -y "${missing[@]}" || return 1
			;;
		arch)
			pacman -S --needed --noconfirm "${missing[@]}" || return 1
			;;
		suse)
			zypper --non-interactive install "${missing[@]}" || return 1
			;;
	esac
	return 0
}

# --------------------------------------------------------------------- CLI ---

version_gt() {
	# true when $1 > $2
	[ "$1" != "$2" ] && [ "$(printf '%s\n%s\n' "$1" "$2" | sort -V | tail -n1)" = "$1" ]
}

install_cli() {
	local src="$1/cli"
	if [ ! -x "$src/cyberghostvpn" ]; then
		say "No bundled CyberGhost CLI found in $src; skipping."
		return 0
	fi
	local bundled installed=""
	bundled="$(cat "$src/version" 2>/dev/null || echo 0)"
	if [ -f "$CLI_DIR/version" ]; then
		installed="$(cat "$CLI_DIR/version" 2>/dev/null)"
	fi

	if [ -x "$CLI_DIR/cyberghostvpn" ] && [ -n "$installed" ] && ! version_gt "$bundled" "$installed"; then
		say "CyberGhost CLI $installed is already installed."
	else
		step "Installing the CyberGhost CLI engine $bundled"
		if [ -L "$CLI_DIR" ] || { [ -e "$CLI_DIR" ] && [ ! -d "$CLI_DIR" ]; }; then
			rm -f "$CLI_DIR"
		fi
		local fresh=0
		[ -d "$CLI_DIR" ] || fresh=1
		mkdir -p "$CLI_DIR/openvpn" "$CLI_DIR/wireguard"
		# copy program files; keep the per-device certificates in openvpn/
		for f in cyberghostvpn version changelog readME.txt update-systemd-resolved; do
			if [ -e "$src/$f" ]; then
				install -m 0644 "$src/$f" "$CLI_DIR/$f.new" && mv -f "$CLI_DIR/$f.new" "$CLI_DIR/$f"
			fi
		done
		[ -f "$src/openvpn/ca.crt" ] && install -m 0644 "$src/openvpn/ca.crt" "$CLI_DIR/openvpn/ca.crt"
		[ -f "$src/wireguard/ca.crt" ] && install -m 0644 "$src/wireguard/ca.crt" "$CLI_DIR/wireguard/ca.crt"
		if [ "$fresh" -eq 1 ] || [ -f "$MARKER" ]; then
			echo "$bundled" > "$MARKER"
		fi
	fi

	# same permission model as the official installer
	chown -R root:root "$CLI_DIR"
	find "$CLI_DIR" -type d -exec chmod 755 {} +
	find "$CLI_DIR" -type f -exec chmod 644 {} +
	chmod 755 "$CLI_DIR/cyberghostvpn"
	[ -f "$CLI_DIR/update-systemd-resolved" ] && chmod 755 "$CLI_DIR/update-systemd-resolved"
	chmod 700 "$CLI_DIR/openvpn"
	find "$CLI_DIR/openvpn" -type f -name '*.key' -exec chmod 600 {} +

	if [ -L "$CLI_LINK" ] || [ ! -e "$CLI_LINK" ]; then
		ln -sfn "$CLI_DIR/cyberghostvpn" "$CLI_LINK"
	fi
	return 0
}

remove_cli() {
	if [ -f "$MARKER" ]; then
		step "Removing the CyberGhost CLI engine"
		if [ -x "$CLI_DIR/cyberghostvpn" ]; then
			USER=root "$CLI_DIR/cyberghostvpn" --stop >/dev/null 2>&1 || true
		fi
		if [ -L "$CLI_LINK" ] && [ "$(readlink "$CLI_LINK")" = "$CLI_DIR/cyberghostvpn" ]; then
			rm -f "$CLI_LINK"
		fi
		rm -rf "$CLI_DIR"
	else
		say "The CyberGhost CLI was not installed by this application; leaving it in place."
	fi
}

# ------------------------------------------------------------------ helper ---

install_helper() {
	local src="$1/system"
	[ -f "$src/cyberghost-vpn-helper" ] || { say "Helper not found in $src"; return 1; }
	step "Installing the privileged helper and polkit policy"
	mkdir -p "$HELPER_DIR" /usr/share/polkit-1/actions
	install -o root -g root -m 0755 "$src/cyberghost-vpn-helper" "$HELPER.new" && mv -f "$HELPER.new" "$HELPER"
	install -o root -g root -m 0644 "$src/org.cgvpn.gui.policy" "$POLICY"
	if [ -f "$src/system-setup.sh" ]; then
		install -o root -g root -m 0755 "$src/system-setup.sh" "$HELPER_DIR/system-setup.sh"
	fi
	date +%s > "$APPIMAGE_MARKER"
}

uninstall_all() {
	"$HELPER" disconnect >/dev/null 2>&1 || true
	nft delete table inet cgvpn_killswitch >/dev/null 2>&1 || true
	rm -rf /run/cyberghost-vpn-gui
	remove_cli
	if [ -f "$APPIMAGE_MARKER" ]; then
		step "Removing the privileged helper and polkit policy"
		rm -f "$POLICY"
		rm -rf "$HELPER_DIR"
	fi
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

case "$cmd" in
	install-all)
		require_root
		[ -n "$payload" ] || fail "missing payload directory"
		step "Checking required packages"
		install_deps || fail "the required packages could not be installed (see the log above)"
		install_cli "$payload" || fail "the CyberGhost CLI could not be installed"
		install_helper "$payload" || fail "the helper could not be installed"
		printf '@@RESULT ok\n'
		;;
	install-packaged)
		require_root
		[ -n "$payload" ] || fail "missing payload directory"
		step "Checking required packages"
		install_deps || fail "the required packages could not be installed (see the log above)"
		install_cli "$payload" || fail "the CyberGhost CLI could not be installed"
		printf '@@RESULT ok\n'
		;;
	install-deps)
		require_root
		install_deps || fail "the required packages could not be installed"
		printf '@@RESULT ok\n'
		;;
	install-cli)
		require_root
		[ -n "$payload" ] || fail "missing payload directory"
		install_cli "$payload" || fail "the CyberGhost CLI could not be installed"
		printf '@@RESULT ok\n'
		;;
	install-helper)
		require_root
		[ -n "$payload" ] || fail "missing payload directory"
		install_helper "$payload" || fail "the helper could not be installed"
		printf '@@RESULT ok\n'
		;;
	remove-cli)
		require_root
		remove_cli
		printf '@@RESULT ok\n'
		;;
	uninstall-all)
		require_root
		uninstall_all
		printf '@@RESULT ok\n'
		;;
	status)
		status
		;;
	*)
		say "Usage: $0 install-all|install-deps|install-cli|install-helper|remove-cli|uninstall-all|status [payload-dir]"
		exit 2
		;;
esac
