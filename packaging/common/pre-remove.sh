#!/bin/sh
# Shared removal logic: stop the VPN, drop the kill switch, remove the CLI engine
# if (and only if) this application installed it.
LIB=/usr/lib/cyberghost-vpn-gui

if [ -x /usr/local/cyberghost/cyberghostvpn ]; then
	USER=root /usr/local/cyberghost/cyberghostvpn --stop >/dev/null 2>&1 || true
fi
if command -v nft >/dev/null 2>&1; then
	nft delete table inet cgvpn_killswitch >/dev/null 2>&1 || true
fi
rm -rf /run/cyberghost-vpn-gui
if [ -x /bin/bash ] && [ -f "$LIB/system/system-setup.sh" ]; then
	/bin/bash "$LIB/system/system-setup.sh" remove-cli | grep -v '^@@' || true
fi
exit 0
