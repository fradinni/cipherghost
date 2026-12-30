#!/bin/bash
# Assembles build/payload: the bundled CyberGhost CLI and the system files.
#
#   build/payload/cli/        CyberGhost CLI (from vendor/cyberghost-cli)
#   build/payload/system/     helper binary, polkit policy, system-setup.sh
#
# The CLI is proprietary software of CyberGhost; it is not stored in this
# repository. scripts/fetch-cli.sh downloads it from the CyberGhost website,
# or takes it from a local copy for offline builds (CGVPN_CLI_ZIP,
# CGVPN_CLI_DIR, CGVPN_OFFLINE=1).
# CGVPN_SKIP_FETCH=1 reuses vendor/cyberghost-cli as it is (the container
# build sets it, because the host has already fetched the CLI).
set -euo pipefail
cd "$(dirname "$0")/.."

VENDOR=vendor/cyberghost-cli
if [ "${CGVPN_SKIP_FETCH:-0}" != 1 ]; then
	bash scripts/fetch-cli.sh
fi
if [ ! -x "$VENDOR/cyberghostvpn" ]; then
	echo "error: CyberGhost CLI missing from $VENDOR; run scripts/fetch-cli.sh" >&2
	exit 1
fi

if [ "${1:-}" = "--vendor-only" ]; then
	echo "CyberGhost CLI vendored in $VENDOR ($(cat "$VENDOR/version" 2>/dev/null || echo '?'))"
	exit 0
fi

HELPER=${CGVPN_HELPER_BIN:-helper/target/release/cyberghost-vpn-helper}
if [ ! -x "$HELPER" ]; then
	echo "Building the helper..."
	cargo build --locked --release --manifest-path helper/Cargo.toml
fi

rm -rf build/payload
mkdir -p build/payload/cli build/payload/system
cp -a "$VENDOR"/. build/payload/cli/
install -m 0755 "$HELPER" build/payload/system/cyberghost-vpn-helper
install -m 0644 system/org.cgvpn.gui.policy build/payload/system/org.cgvpn.gui.policy
install -m 0755 system/system-setup.sh build/payload/system/system-setup.sh
chmod 755 build/payload/cli/cyberghostvpn build/payload/cli/update-systemd-resolved 2>/dev/null || true
# Reproducible: fixed timestamps, names in order, root ownership.
EPOCH=${SOURCE_DATE_EPOCH:-$(git log -1 --format=%ct 2>/dev/null || date +%s)}
find build/payload -exec touch -h -d "@$EPOCH" {} +
# The AppImage carries the payload as a tarball (see paths::payload_archive).
tar --sort=name --mtime="@$EPOCH" --owner=0 --group=0 --numeric-owner -C build/payload -cf build/payload.tar .
cp build/payload/cli/version build/cli-version
echo "Payload ready: build/payload (CLI $(cat build/payload/cli/version 2>/dev/null || echo '?'))"
