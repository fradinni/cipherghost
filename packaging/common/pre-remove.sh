#!/bin/sh
# Shared removal logic: disconnect the VPN of the CLI (and no other VPN), drop
# the kill switch, remove the CLI engine if (and only if) this application
# installed it. system-setup.sh does the work through the helper.
LIB=/usr/lib/cipherghost

if [ -x /bin/bash ] && [ -f "$LIB/system/system-setup.sh" ]; then
	/bin/bash "$LIB/system/system-setup.sh" remove-cli |
		sed -e 's/^@@STEP /  -> /' -e 's/^@@RESULT fail /warning: /' -e '/^@@/d' || true
else
	if command -v nft >/dev/null 2>&1; then
		for t in cipherghost_killswitch cipherghost_v6guard; do
			nft delete table inet "$t" >/dev/null 2>&1 || true
		done
	fi
	rm -rf /run/cipherghost
fi
exit 0
