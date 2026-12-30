#!/bin/bash
# Assembles build/payload: the bundled CyberGhost CLI and the system files.
#
#   build/payload/cli/        CyberGhost CLI (from vendor/cyberghost-cli)
#   build/payload/system/     helper binary, polkit policy, system-setup.sh
#
# The CLI is proprietary software of CyberGhost; it is not stored in this
# repository. It is copied from CGVPN_CLI_DIR (default: the extracted official
# package on the Desktop, or an existing /usr/local/cyberghost install).
set -euo pipefail
cd "$(dirname "$0")/.."

VENDOR=vendor/cyberghost-cli
if [ ! -x "$VENDOR/cyberghostvpn" ]; then
	src="${CGVPN_CLI_DIR:-}"
	if [ -z "$src" ]; then
		for c in "$HOME"/Desktop/cyberghostvpn-linux-x86_64-*/cyberghost /usr/local/cyberghost; do
			if [ -x "$c/cyberghostvpn" ]; then src="$c"; break; fi
		done
	fi
	if [ -z "$src" ] || [ ! -x "$src/cyberghostvpn" ]; then
		echo "error: CyberGhost CLI not found. Set CGVPN_CLI_DIR to the extracted 'cyberghost' folder of the official package." >&2
		exit 1
	fi
	echo "Using CyberGhost CLI from $src"
	mkdir -p "$VENDOR/openvpn" "$VENDOR/wireguard"
	for f in cyberghostvpn version changelog readME.txt update-systemd-resolved; do
		[ -e "$src/$f" ] && cp "$src/$f" "$VENDOR/$f"
	done
	# only the public CA certificates, never per-device keys
	[ -r "$src/openvpn/ca.crt" ] && cp "$src/openvpn/ca.crt" "$VENDOR/openvpn/ca.crt" || true
	[ -r "$src/wireguard/ca.crt" ] && cp "$src/wireguard/ca.crt" "$VENDOR/wireguard/ca.crt" || true
fi

if [ "${1:-}" = "--vendor-only" ]; then
	echo "CyberGhost CLI vendored in $VENDOR ($(cat "$VENDOR/version" 2>/dev/null || echo '?'))"
	exit 0
fi

HELPER=${CGVPN_HELPER_BIN:-helper/target/release/cyberghost-vpn-helper}
if [ ! -x "$HELPER" ]; then
	echo "Building the helper..."
	cargo build --release --manifest-path helper/Cargo.toml
fi

rm -rf build/payload
mkdir -p build/payload/cli build/payload/system
cp -a "$VENDOR"/. build/payload/cli/
install -m 0755 "$HELPER" build/payload/system/cyberghost-vpn-helper
install -m 0644 system/org.cgvpn.gui.policy build/payload/system/org.cgvpn.gui.policy
install -m 0755 system/system-setup.sh build/payload/system/system-setup.sh
chmod 755 build/payload/cli/cyberghostvpn build/payload/cli/update-systemd-resolved 2>/dev/null || true
# The AppImage carries the payload as a tarball (see paths::payload_archive).
tar --owner=0 --group=0 -C build/payload -cf build/payload.tar .
cp build/payload/cli/version build/cli-version
echo "Payload ready: build/payload (CLI $(cat build/payload/cli/version 2>/dev/null || echo '?'))"
