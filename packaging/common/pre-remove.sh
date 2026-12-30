#!/bin/sh
# Shared removal logic: disconnect CyberGhost VPN (and no other VPN), drop the
# kill switch, remove the CLI engine if (and only if) this application
# installed it. system-setup.sh does the work through the helper.
LIB=/usr/lib/cyberghost-vpn-gui

if [ -x /bin/bash ] && [ -f "$LIB/system/system-setup.sh" ]; then
	/bin/bash "$LIB/system/system-setup.sh" remove-cli |
		sed -e 's/^@@STEP /  -> /' -e 's/^@@RESULT fail /warning: /' -e '/^@@/d' || true
else
	if command -v nft >/dev/null 2>&1; then
		nft delete table inet cgvpn_killswitch >/dev/null 2>&1 || true
	fi
	rm -rf /run/cyberghost-vpn-gui
fi
exit 0
