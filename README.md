<p align="center">
  <img src="docs/header.svg" alt="CipherGhost - A CyberGhost VPN client for Linux" width="100%">
</p>

<p align="center">
  <a href="https://github.com/fradinni/cipherghost/releases/latest"><img alt="Latest release" src="https://img.shields.io/github/v/release/fradinni/cipherghost?style=flat-square&color=2DD4BF&labelColor=0E1417"></a>
  <a href="https://github.com/fradinni/cipherghost/releases"><img alt="Downloads" src="https://img.shields.io/github/downloads/fradinni/cipherghost/total?style=flat-square&color=2DD4BF&labelColor=0E1417"></a>
  <img alt="Linux x86_64" src="https://img.shields.io/badge/Linux-x86__64-2DD4BF?style=flat-square&logo=linux&logoColor=white&labelColor=0E1417">
  <img alt="WireGuard and OpenVPN" src="https://img.shields.io/badge/WireGuard%C2%AE%20%C2%B7%20OpenVPN-2DD4BF?style=flat-square&labelColor=0E1417">
</p>

<p align="center">
  <b>CipherGhost - A CyberGhost VPN client for Linux</b><br>
  One click to connect, every country, city and server one search away, and a kill switch<br>
  that never lets a packet slip, in a desktop app designed for Linux.
</p>

<p align="center">
  <a href="#-install"><b>Download</b></a> ·
  <a href="#-features">Features</a> ·
  <a href="#-faq">FAQ</a> ·
  <a href="#-for-developers">Developers</a>
</p>

<p align="center">
  <img src="docs/screenshots/expanded.png" alt="The main window: connection status, traffic and the location list" width="860">
</p>

## ✨ Features

- **One-click protection.** Hit **Connect** and you're on the best location near you, or
  on any country, city or server you pick. Your favorites and recent locations are one
  click away on the home screen.
- **Every server at hand.** One search for countries, cities and streaming services (270
  of them). Open a country to see its cities and servers in place, sort by distance or
  load, and star your favorites. Each country shows its average load.
- **See what's going on.** Your protection status, VPN IP, live traffic of the last minute,
  and the kill switch and leak protections, all on the home screen.
- **Fast and modern.** WireGuard® with an automatic OpenVPN fallback, or OpenVPN over UDP
  or TCP if you prefer.
- **A kill switch that means it.** If the tunnel drops, all traffic is blocked until you
  reconnect, even while the app reconnects. Containers and VMs are covered too, and IPv6
  leaks are blocked.
- **Smart rules.** Connect at launch, reconnect automatically when the connection drops,
  and connect as soon as you join an unsecured Wi-Fi.
- **Made for Linux desktops.** One window that adapts to its size, from a narrow sidebar to
  a full window; a theme that follows your desktop (or dark or light); keyboard shortcuts;
  a tray icon that shows your status at a glance, desktop notifications and launch at login.
- **Nothing else to install.** The official CyberGhost Linux CLI is bundled, and no
  terminal or `sudo` is needed to connect.

<p align="center">
  <img src="docs/screenshots/connected.png" alt="Narrow window while connected" height="340">
  &nbsp;
  <img src="docs/screenshots/cities-light.png" alt="Choosing a city in the light theme" height="340">
</p>

## 📦 Install

You need a CyberGhost VPN subscription and a 64-bit (x86_64) Linux: Ubuntu 22.04 or
newer, or any current Debian, Fedora or Arch release. openSUSE is not supported yet.

**The easy way:** the universal installer picks the right package for your distribution.

```bash
curl -LO https://github.com/fradinni/cipherghost/releases/latest/download/CipherGhost-1.0.0-linux-x86_64-setup.run
chmod +x CipherGhost-1.0.0-linux-x86_64-setup.run
./CipherGhost-1.0.0-linux-x86_64-setup.run
```

**Or pick your package** from the [latest release](https://github.com/fradinni/cipherghost/releases/latest):

| Distribution | Download | Install with |
|---|---|---|
| Debian, Ubuntu, Linux Mint, Pop!_OS | [`.deb`](https://github.com/fradinni/cipherghost/releases/latest/download/cipherghost_1.0.0_amd64.deb) | `sudo apt install ./cipherghost_1.0.0_amd64.deb` |
| Fedora, RHEL, Alma, Rocky 9 (EPEL) | [`.rpm`](https://github.com/fradinni/cipherghost/releases/latest/download/cipherghost-1.0.0-1.x86_64.rpm) | `sudo dnf install ./cipherghost-1.0.0-1.x86_64.rpm` |
| Arch Linux, Manjaro, EndeavourOS | [`.pkg.tar.zst`](https://github.com/fradinni/cipherghost/releases/latest/download/cipherghost-1.0.0-1-x86_64.pkg.tar.zst) | `sudo pacman -U cipherghost-1.0.0-1-x86_64.pkg.tar.zst` |
| Any distribution, no install | [`AppImage`](https://github.com/fradinni/cipherghost/releases/latest/download/CipherGhost-1.0.0-x86_64.AppImage) | `chmod +x CipherGhost-1.0.0-x86_64.AppImage` and run it |

Each release also has a `.tar.gz` with every package and an `install.sh`, and the
SHA-256 sums of all files.

### First launch

Open **CipherGhost** from your applications menu and sign in with the username and
password of your VPN account. This registers your computer as a device, once.

With the AppImage, the first launch shows a **System setup** screen: click **Install
components** and enter your password once. It sets up what a VPN needs on Linux
(OpenVPN, WireGuard, the official CLI and a small helper).

### Uninstall

| Installed with | Remove with |
|---|---|
| The universal installer | `./CipherGhost-1.0.0-linux-x86_64-setup.run --uninstall` |
| `.deb` | `sudo apt remove cipherghost`, or your software center |
| `.rpm` | `sudo dnf remove cipherghost`, or your software center |
| Arch package | `sudo pacman -R cipherghost`, or your software center |
| AppImage | **Settings → About → Uninstall CipherGhost** |

**Settings → About → Uninstall CipherGhost** works for every installation type. For a
distribution package it delegates the removal to your package manager (never touching the
package database directly); for the AppImage it removes the system components, the menu
entry and the AppImage file itself, then closes. A checkbox also removes your settings,
cache and VPN login (`~/.cyberghost`); leave it unticked to keep them. The autostart entry
is always removed. Shared distribution packages such as OpenVPN, WireGuard tools and
nftables are left installed. On the setup and login screens, **Uninstall CipherGhost** is
also available at the bottom.

## ❓ FAQ

<details>
<summary><b>Is this the official CyberGhost app?</b></summary>

No. CipherGhost is an unofficial, open-source app built on top of the official Linux CLI
of the VPN service, which it bundles unmodified. It is not affiliated with CyberGhost, a
trademark of its owner.
</details>

<details>
<summary><b>What does it install on my system?</b></summary>

What any VPN needs on Linux: `openvpn`, `wireguard-tools`, `nftables` and `polkit` from
your distribution, the official CLI in `/usr/local/cyberghost` (where the CLI expects
to be) and a small helper that lets you connect without a terminal or password. An
existing installation of the official CLI is kept.
</details>

<details>
<summary><b>Which keyboard shortcuts are there?</b></summary>

<kbd>Ctrl</kbd>+<kbd>F</kbd> searches the locations, <kbd>Ctrl</kbd>+<kbd>Enter</kbd>
connects or disconnects, <kbd>Ctrl</kbd>+<kbd>,</kbd> opens the settings and
<kbd>Esc</kbd> goes back. In the location list, the arrow keys move and open countries,
<kbd>Enter</kbd> connects and <kbd>F</kbd> adds a favorite.
</details>

<details>
<summary><b>Why does city search take a moment the first time?</b></summary>

The official CLI can only list the cities of one country at a time, so CipherGhost
collects them in the background (a few minutes, once an hour at most) and keeps the list
on disk. Countries can be browsed right away; city search fills in as the list grows.
</details>

<details>
<summary><b>Can I still reach my printer or NAS with the kill switch on?</b></summary>

Yes: turn on **Local network access** on the home screen (or in **Settings → Privacy**).
DNS queries to LAN resolvers stay blocked, so your lookups never leak.
</details>

<details>
<summary><b>Does it get along with my other VPNs?</b></summary>

Mostly. Connecting ends other OpenVPN and WireGuard tunnels: that is how the official CLI
works. When CipherGhost is not connected, disconnecting or uninstalling leaves your other
VPNs alone.
</details>

<details>
<summary><b>What is not supported?</b></summary>

The official CLI has no IKEv2, no dedicated IP, gaming or NoSpy servers, no split
tunneling and no content blocker, so the app can't offer them. Only x86_64 is supported.
</details>

<details>
<summary><b>How do I remove this computer from my VPN account?</b></summary>

Logging out removes your password and session but keeps the device registration. To
remove the device, use your account page on the VPN provider's website.
</details>

<details>
<summary><b>Something is wrong. Where do I look?</b></summary>

**Settings → About** shows the state of every component, has a **Repair installation**
button and shows the session and OpenVPN logs. If that doesn't help,
[open an issue](https://github.com/fradinni/cipherghost/issues).
</details>

<details>
<summary><b>On Arch, pacman says files already exist</b></summary>

This happens when you ran the AppImage setup before. The universal installer handles it;
by hand:

```bash
sudo pacman -U --overwrite '/usr/libexec/cipherghost/*' \
  --overwrite /usr/share/polkit-1/actions/io.github.fradinni.cipherghost.policy \
  cipherghost-1.0.0-1-x86_64.pkg.tar.zst
```
</details>

## 🛠 For developers

A [Tauri 2](https://tauri.app) app (Rust and React) with a small privileged Rust helper.

```bash
npm install
npm run dist     # builds every package and the AppImage into release/ (podman or docker)
npx vite         # the UI alone in a browser, with a mocked backend
```

- [Development](docs/development.md): requirements, building, the bundled CLI, tests and
  the project layout.
- [How it works](docs/architecture.md): system components, connection flow, kill switch,
  CLI internals and security.
- [Releasing](docs/releasing.md): versioning, GitHub Actions and local releases.
- [Changelog](CHANGELOG.md)

---

<p align="center">
  <sub>Unofficial project, not affiliated with CyberGhost. CyberGhost is a trademark of its owner.<br>
  The app is MIT licensed; the bundled CLI is proprietary software of its vendor.<br>
  WireGuard is a registered trademark of Jason A. Donenfeld.</sub>
</p>
