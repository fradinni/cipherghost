# How it works

Technical background on CipherGhost, a CyberGhost VPN client for Linux built on the
service's official Linux CLI ("the CLI" below): what it installs, how a connection is
made, how the kill switch works and what the app learned about the CLI.

- [What lives on the system](#what-lives-on-the-system)
- [Overview](#overview)
- [Kill switch](#kill-switch)
- [The CLI](#the-cli)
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
distribution packages, via apt, dnf, pacman or zypper). **Settings → About → Uninstall
CipherGhost** removes everything: for a package it delegates to the package manager, for
the AppImage it removes the helper, policy, CLI, menu integration and the AppImage file.
An uninstall manifest in `/var/lib/cipherghost` records the files installed outside
packages, so only what CipherGhost created is removed (package-owned files and an existing
official CLI installation are kept). The same cleanup runs in the package scripts, the
universal installer and the GUI. `system/system-setup.sh` does this work for both the
AppImage and the packages.

## Overview

```
┌────────────── GUI (Tauri 2: Rust + React) ───────────────┐
│ lists:   cyberghostvpn --traffic|--torrent|--streaming … │  runs as you, output parsed
│ connect: pkexec cipherghost-helper connect …             │──┐
└──────────────────────────────────────────────────────────┘  │ polkit (io.github.fradinni.cipherghost.helper)
                       ┌──────────────────────────────────────┘
                       ▼
          /usr/libexec/cipherghost/cipherghost-helper  (root)
            ├─ validates every argument (country, city, server, service, protocol)
            ├─ runs /usr/local/cyberghost/cyberghostvpn on a pty (live progress)
            │    with SUDO_USER/SUDO_UID set, as the CLI expects
            ├─ applies or removes the nftables kill switch (table inet cipherghost_killswitch)
            │    and the IPv6 guard (table inet cipherghost_v6guard)
            └─ one operation at a time (lock in /run/cipherghost); a disconnect
                 cancels a running connect
```

- **Best location** takes the VPN country closest to the user's IP location, then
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

While connected, the IPv6 guard rejects IPv6 traffic outside the tunnel: the VPN
tunnels are IPv4 only.

## The CLI

These findings come from reverse engineering the CLI, a PyInstaller-packed Python 3.11
program:

- **Server lists** come from the vendor's v2 API. The app calls the CLI and parses its
  ASCII tables.
  - Values are passed as separate arguments; the CLI lowercases them.
  - `--server` also needs `--country-code` and `--city`.
  - The CLI has no command that lists every city, so the app builds a **city index** (the
    cities of every country) for the search and the per-country load. It runs in the
    background when the location list asks for it, at most once an hour, and is kept in
    `~/.config/cipherghost/cache/cities-<protocol>-<type>.json`. It makes one CLI
    call at a time, lets the user's own list requests go first and pauses while a
    connection is being made. Called more often than every few seconds, the CLI stalls for
    about half a minute (measured: stalls with 1.5 s between calls, none in 30 calls 5 s
    apart), so index calls keep 5 s from any other CLI call, and only one index is built
    at a time. If a stall happens anyway, the call gives
    up after 8 s, the build backs off and the country is retried at the end. A full index
    of about 100 countries takes about 10 minutes; partial results are sent to the UI every
    10 countries.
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
    no root needed. The CLI's OpenVPN is recognised by its command line
    (`--cd /usr/local/cyberghost/openvpn`), so other VPNs (NetworkManager OpenVPN,
    Tailscale, WARP, ...) are never mistaken for it.
- **Output buffering**: on a pipe the CLI holds its output until it exits. The helper
  runs it on a pseudo-terminal so connection steps show up live.
- **Home directory**: the CLI hardcodes `/home/<user>/.cyberghost` for its configuration.
- **Other VPNs**: the CLI's `--connect` and `--stop` end every OpenVPN process and take
  down every WireGuard interface on the system, not only its own. The app only calls
  `--stop` (disconnect, uninstall) when one of the CLI's tunnels is up.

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
