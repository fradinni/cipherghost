# How it works

Technical background on CyberGhost VPN for Linux: what it installs, how a connection is
made, how the kill switch works and what the app learned about the CyberGhost CLI.

- [What lives on the system](#what-lives-on-the-system)
- [Overview](#overview)
- [Kill switch](#kill-switch)
- [The CyberGhost CLI](#the-cyberghost-cli)
- [Security](#security)

## What lives on the system

The CLI is a self-contained PyInstaller binary, so the app ships it and you never install
it separately. A few things still have to live on the system, because a VPN tunnel needs
root and kernel features:

- the **`openvpn`** and **`wireguard-tools`** binaries, which the CLI runs as root;
- the CLI itself at `/usr/local/cyberghost`: the path is hardcoded in the CLI, which also
  writes per-device certificates there;
- a small **privileged helper** with a **polkit policy**, so the desktop session can
  connect without a terminal or `sudo`.

The distribution packages install all of this automatically and pull in `openvpn`,
`wireguard-tools`, `nftables` and `polkit` through the package manager. An existing
official CLI installation is kept.

The AppImage runs a one-time "System setup" screen instead: **Install components** asks
for the administrator password once and installs the same pieces (including the
distribution packages, via apt, dnf, pacman or zypper). **Help & About → Remove system
components** undoes it. `system/system-setup.sh` does this work for both the AppImage
and the packages.

## Overview

```
┌────────────── GUI (Tauri 2: Rust + React) ───────────────┐
│ lists:   cyberghostvpn --traffic|--torrent|--streaming … │  runs as you, output parsed
│ connect: pkexec cyberghost-vpn-helper connect …          │──┐
└──────────────────────────────────────────────────────────┘  │ polkit (org.cgvpn.gui.helper)
                       ┌──────────────────────────────────────┘
                       ▼
          /usr/libexec/cyberghost-vpn-gui/cyberghost-vpn-helper  (root)
            ├─ validates every argument (country, city, server, service, protocol)
            ├─ runs /usr/local/cyberghost/cyberghostvpn on a pty (live progress)
            │    with SUDO_USER/SUDO_UID set, as the CLI expects
            ├─ applies or removes the nftables kill switch (table inet cgvpn_killswitch)
            │    and the IPv6 guard (table inet cgvpn_v6guard)
            └─ one operation at a time (lock in /run/cyberghost-vpn-gui); a disconnect
                 cancels a running connect
```

- **Best location** takes the CyberGhost country closest to the user's IP location, then
  the city with the lowest load.
- **Automatic protocol** tries WireGuard® first and falls back to OpenVPN.
- **Automatic reconnection** makes up to 4 attempts (after 3, 10, 30 and 60 s), only
  while a network is available. It also triggers when a WireGuard tunnel stops
  responding.
- **Connect on unsecured Wi-Fi** watches NetworkManager.

## Kill switch

The kill switch uses nftables. It has three states, each loaded atomically with one
`nft -f`:

- **connecting**: everything is dropped except root-owned sockets (the CLI, OpenVPN,
  wg-quick) and the local DNS resolver (`systemd-resolve`, `dnsmasq`);
- **connected**: only the tunnel interface and the packets to the VPN server (its address,
  or the WireGuard fwmark) leave the machine;
- **blocked**: after a drop or a failed reconnect, nothing leaves except DHCP, neighbour
  discovery and, if allowed, the LAN.

Forwarded traffic (containers, VMs, hotspot clients) is covered too. With LAN access
allowed, DNS queries to LAN resolvers stay blocked.

While connected, the IPv6 guard rejects IPv6 traffic outside the tunnel: the CyberGhost
tunnels are IPv4 only.

## The CyberGhost CLI

These findings come from reverse engineering the CLI, a PyInstaller-packed Python 3.11
program:

- **Server lists** come from the CyberGhost v2 API. The app calls the CLI and parses its
  ASCII tables.
  - Values are passed as separate arguments; the CLI lowercases them.
  - `--server` also needs `--country-code` and `--city`.
- **Login**: `--setup` reads `CG_USERNAME`/`CG_PASSWORD` from the environment. The helper
  answers the overwrite prompts, so logging in again keeps the existing device
  registration.
  - The CLI never checks the password during setup, so the helper checks it afterwards and
    rolls the configuration back if it is wrong.
- **Tunnels**:
  - WireGuard runs through `wg-quick` on an interface called `cyberghost`.
  - OpenVPN runs as a daemon on a `tun*` interface and logs to
    `/var/log/cyberghost/<user>/`.
  - The app finds the active tunnel and reads traffic counters from `/sys/class/net`, with
    no root needed. CyberGhost's OpenVPN is recognised by its command line
    (`--cd /usr/local/cyberghost/openvpn`), so other VPNs (NetworkManager OpenVPN,
    Tailscale, WARP, ...) are never mistaken for it.
- **Output buffering**: on a pipe the CLI holds its output until it exits. The helper
  runs it on a pseudo-terminal so connection steps show up live.
- **Home directory**: the CLI hardcodes `/home/<user>/.cyberghost` for its configuration.
- **Other VPNs**: the CLI's `--connect` and `--stop` end every OpenVPN process and take
  down every WireGuard interface on the system, not only CyberGhost's. The app only calls
  `--stop` (disconnect, uninstall) when a CyberGhost tunnel is up.

## Security

The polkit rule lets the logged-in desktop user connect and disconnect without a
password, as NetworkManager does for VPNs. Inactive and remote sessions need
administrator authentication.

The helper:

- only runs the root-owned CLI, after checking the ownership and permissions of the
  binary and every parent directory;
- never takes free-form commands: every argument is validated;
- always acts on the calling user's own configuration: it refuses a `/home/<user>` or
  `~/.cyberghost` that is a symlink or not owned by the user, and drops root's
  supplementary groups before touching user files.

The bundled CLI is checked against SHA-256 pins on every build (see
[Development](development.md#the-bundled-cli)).
