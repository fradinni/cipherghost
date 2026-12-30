#!/bin/bash
# Live connection test: connects through the installed privileged helper with
# WireGuard, OpenVPN UDP and OpenVPN TCP, checks the tunnel, the kill switch
# and the IPv6 guard, then disconnects and checks that everything is undone.
#
# Needs an installed app (helper + polkit policy + CLI), a logged-in
# VPN account and an active desktop session (pkexec is authorised
# without a password there). It changes the network of this machine for a
# few minutes and ends every other OpenVPN process and WireGuard interface,
# like the CLI does when it connects.
#
# Usage: scripts/connect-test.sh [wireguard] [openvpn-udp] [openvpn-tcp]
#   CIPHERGHOST_TEST_COUNTRY   country code to connect to (default: de)
#   CIPHERGHOST_HELPER         helper path (default: the installed one)
set -uo pipefail

HELPER=${CIPHERGHOST_HELPER:-/usr/libexec/cipherghost/cipherghost-helper}
COUNTRY=${CIPHERGHOST_TEST_COUNTRY:-de}
IP_URL=https://api.ipify.org
IP6_URL=https://api6.ipify.org
RUN_DIR=/run/cipherghost
CASES=("$@")
[ ${#CASES[@]} -gt 0 ] || CASES=(wireguard openvpn-udp openvpn-tcp)

pass=0
failed=0
ok() { printf '  ok    %s\n' "$*"; pass=$((pass + 1)); }
ko() { printf '  FAIL  %s\n' "$*"; failed=$((failed + 1)); }
check() { local what=$1; shift; if "$@" >/dev/null 2>&1; then ok "$what"; else ko "$what"; fi; }
check_not() { local what=$1; shift; if "$@" >/dev/null 2>&1; then ko "$what"; else ok "$what"; fi; }
public_ip() { curl -4 -fsS --max-time 10 "$@" "$IP_URL" 2>/dev/null; }
status() { "$HELPER" status | sed -n 's/^@@STATUS //p'; }

[ -x "$HELPER" ] || { echo "helper not installed at $HELPER" >&2; exit 2; }
[ -x /usr/local/cyberghost/cyberghostvpn ] || { echo "the official CLI is not installed" >&2; exit 2; }
[ -s "$HOME/.cyberghost/config.ini" ] || { echo "not logged in to the VPN account (no ~/.cyberghost/config.ini)" >&2; exit 2; }
case "$(status)" in
	down*) ;;
	*) echo "a VPN tunnel of the CLI is already up: disconnect first" >&2; exit 2 ;;
esac

# Whatever happens, leave the machine disconnected and unblocked.
cleanup() {
	pkexec "$HELPER" disconnect >/dev/null 2>&1
	pkexec "$HELPER" killswitch-off >/dev/null 2>&1
}
trap cleanup EXIT
trap 'exit 130' INT TERM

echo "Helper $("$HELPER" version | sed -n 's/^@@VERSION //p'), CLI $(cat /usr/local/cyberghost/version), country $COUNTRY"
PHYS=$(ip -4 route show default | awk '{ for (i = 1; i < NF; i++) if ($i == "dev") { print $(i + 1); exit } }')
HOME_IP=$(public_ip) || { echo "no internet access before connecting" >&2; exit 2; }
HAS_V6=0
curl -6 -fsS --max-time 5 -o /dev/null "$IP6_URL" 2>/dev/null && HAS_V6=1
CAN_BIND=0
[ -n "$PHYS" ] && public_ip --interface "$PHYS" >/dev/null && CAN_BIND=1
echo "Public IP $HOME_IP via $PHYS, IPv6 $([ $HAS_V6 = 1 ] && echo available || echo unavailable)"

run_case() {
	local name=$1 args out result iface vpn_ip start secs
	case "$name" in
		wireguard) args=(--protocol wireguard) ;;
		openvpn-udp) args=(--protocol openvpn --transport udp) ;;
		openvpn-tcp) args=(--protocol openvpn --transport tcp) ;;
		*) echo "unknown case: $name" >&2; failed=$((failed + 1)); return ;;
	esac
	echo
	echo "== $name"
	start=$(date +%s)
	out=$(pkexec "$HELPER" connect "${args[@]}" --country "$COUNTRY" --killswitch 2>&1)
	secs=$(($(date +%s) - start))
	result=$(sed -n 's/^@@RESULT //p' <<<"$out" | tail -n1)
	if [[ "$result" != ok* ]]; then
		ko "connect: ${result:-no result} (${secs}s)"
		grep -v '^@@' <<<"$out" | tail -n 15 | sed 's/^/        /'
		cleanup
		return
	fi
	iface=${result##* }
	ok "connect in ${secs}s on $iface"
	check "helper status is up with the kill switch" grep -q "^up ${name%%-*} $iface killswitch=on" <<<"$(status)"
	check "interface $iface exists" test -d "/sys/class/net/$iface"
	check "tunnel record in $RUN_DIR" test -s "$RUN_DIR/tunnel"
	vpn_ip=$(public_ip)
	if [ -n "$vpn_ip" ] && [ "$vpn_ip" != "$HOME_IP" ]; then ok "public IP is now $vpn_ip"; else ko "public IP through the VPN: '${vpn_ip}'"; fi
	check "DNS resolves" getent ahostsv4 example.com
	if [ $CAN_BIND = 1 ]; then
		check_not "traffic forced out of $PHYS is blocked" public_ip --interface "$PHYS"
	fi
	if [ $HAS_V6 = 1 ]; then
		check_not "IPv6 outside the tunnel is blocked" curl -6 -fsS --max-time 5 -o /dev/null "$IP6_URL"
	fi
	sleep 2
	local rx tx
	rx=$(cat "/sys/class/net/$iface/statistics/rx_bytes" 2>/dev/null || echo 0)
	tx=$(cat "/sys/class/net/$iface/statistics/tx_bytes" 2>/dev/null || echo 0)
	if [ "$rx" -gt 0 ] && [ "$tx" -gt 0 ]; then ok "traffic counters rx=$rx tx=$tx"; else ko "traffic counters rx=$rx tx=$tx"; fi

	out=$(pkexec "$HELPER" disconnect 2>&1)
	result=$(sed -n 's/^@@RESULT //p' <<<"$out" | tail -n1)
	if [ "$result" = ok ]; then ok "disconnect"; else ko "disconnect: $result"; fi
	check "helper status is down, kill switch off" grep -q '^down - - killswitch=off' <<<"$(status)"
	check_not "interface $iface is gone" test -d "/sys/class/net/$iface"
	check_not "kill switch marker removed" test -e "$RUN_DIR/killswitch"
	check_not "tunnel record removed" test -e "$RUN_DIR/tunnel"
	if [ "$(public_ip)" = "$HOME_IP" ]; then ok "public IP is back to $HOME_IP"; else ko "public IP after disconnect"; fi
	if [ $HAS_V6 = 1 ]; then
		check "IPv6 works again" curl -6 -fsS --max-time 10 -o /dev/null "$IP6_URL"
	fi
}

for c in "${CASES[@]}"; do
	run_case "$c"
done

echo
echo "$pass passed, $failed failed"
[ "$failed" -eq 0 ]
