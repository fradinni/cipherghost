<p align="center">
  <img src="docs/header.svg" alt="CyberGhost VPN for Linux" width="100%">
</p>

<p align="center">
  <a href="https://github.com/fradinni/cyberghost-vpn-linux/releases/latest"><img alt="Latest release" src="https://img.shields.io/github/v/release/fradinni/cyberghost-vpn-linux?style=flat-square&color=FFCC00&labelColor=1C1E30"></a>
  <a href="https://github.com/fradinni/cyberghost-vpn-linux/releases"><img alt="Downloads" src="https://img.shields.io/github/downloads/fradinni/cyberghost-vpn-linux/total?style=flat-square&color=FFCC00&labelColor=1C1E30"></a>
  <img alt="Linux x86_64" src="https://img.shields.io/badge/Linux-x86__64-FFCC00?style=flat-square&logo=linux&logoColor=white&labelColor=1C1E30">
  <img alt="WireGuard and OpenVPN" src="https://img.shields.io/badge/WireGuard%C2%AE%20%C2%B7%20OpenVPN-FFCC00?style=flat-square&labelColor=1C1E30">
</p>

<p align="center">
  <b>The CyberGhost VPN app Linux never had.</b><br>
  One click to connect, a full server browser and a kill switch that never lets a packet slip,<br>
  in a desktop app that looks and feels like the official Windows and macOS clients.
</p>

<p align="center">
  <a href="#-install"><b>Download</b></a> ·
  <a href="#-features">Features</a> ·
  <a href="#-faq">FAQ</a> ·
  <a href="#-for-developers">Developers</a>
</p>

<p align="center">
  <img src="docs/screenshots/expanded.png" alt="The main window with the server browser open" width="860">
</p>

## ✨ Features

- **One-click protection.** Hit the power ring and you're connected to the best location
  near you, or to any country, city or server you pick.
- **Every server at hand.** Browse all locations, or servers for torrenting and for
  streaming (270 services). Search, sort by distance or load, and star your favorites.
- **Fast and modern.** WireGuard® with an automatic OpenVPN fallback, or OpenVPN over UDP
  or TCP if you prefer.
- **A kill switch that means it.** If the tunnel drops, all traffic is blocked until you
  reconnect, even while the app reconnects. Containers and VMs are covered too, and IPv6
  leaks are blocked.
- **Smart rules.** Connect at launch, reconnect automatically when the connection drops,
  and connect as soon as you join an unsecured Wi-Fi.
- **Always within reach.** A tray icon that shows your status at a glance, desktop
  notifications, launch at login, and dark or light theme.
- **Nothing else to install.** The official CyberGhost Linux CLI is bundled, and no
  terminal or `sudo` is needed to connect.

<p align="center">
  <img src="docs/screenshots/connected.png" alt="Compact window while connected" height="340">
  &nbsp;
  <img src="docs/screenshots/cities-light.png" alt="Choosing a city in the light theme" height="340">
</p>

## 📦 Install

You need a CyberGhost VPN subscription and a 64-bit (x86_64) Linux: Ubuntu 22.04 or
newer, or any current Debian, Fedora, Arch or openSUSE release.

**The easy way:** the universal installer picks the right package for your distribution.

```bash
curl -LO https://github.com/fradinni/cyberghost-vpn-linux/releases/latest/download/CyberGhost_VPN-1.0.0-linux-x86_64-setup.run
chmod +x CyberGhost_VPN-1.0.0-linux-x86_64-setup.run
./CyberGhost_VPN-1.0.0-linux-x86_64-setup.run
```

**Or pick your package** from the [latest release](https://github.com/fradinni/cyberghost-vpn-linux/releases/latest):

| Distribution | Download | Install with |
|---|---|---|
| Debian, Ubuntu, Linux Mint, Pop!_OS | [`.deb`](https://github.com/fradinni/cyberghost-vpn-linux/releases/latest/download/cyberghost-vpn-gui_1.0.0_amd64.deb) | `sudo apt install ./cyberghost-vpn-gui_1.0.0_amd64.deb` |
| Fedora, RHEL, Alma, Rocky 9 (EPEL) | [`.rpm`](https://github.com/fradinni/cyberghost-vpn-linux/releases/latest/download/cyberghost-vpn-gui-1.0.0-1.x86_64.rpm) | `sudo dnf install ./cyberghost-vpn-gui-1.0.0-1.x86_64.rpm` |
| Arch Linux, Manjaro, EndeavourOS | [`.pkg.tar.zst`](https://github.com/fradinni/cyberghost-vpn-linux/releases/latest/download/cyberghost-vpn-gui-1.0.0-1-x86_64.pkg.tar.zst) | `sudo pacman -U cyberghost-vpn-gui-1.0.0-1-x86_64.pkg.tar.zst` |
| Any distribution, no install | [`AppImage`](https://github.com/fradinni/cyberghost-vpn-linux/releases/latest/download/CyberGhost_VPN-1.0.0-x86_64.AppImage) | `chmod +x CyberGhost_VPN-1.0.0-x86_64.AppImage` and run it |

Each release also has a `.tar.gz` with every package and an `install.sh`, and the
SHA-256 sums of all files.

### First launch

Open **CyberGhost VPN** from your applications menu and log in with your CyberGhost
username and password. This registers your computer as a device, once.

With the AppImage, the first launch shows a **System setup** screen: click **Install
components** and enter your password once. It sets up what a VPN needs on Linux
(OpenVPN, WireGuard, the CyberGhost CLI and a small helper).

### Uninstall

| Installed with | Remove with |
|---|---|
| The universal installer | `./CyberGhost_VPN-1.0.0-linux-x86_64-setup.run --uninstall` |
| `.deb` | `sudo apt remove cyberghost-vpn-gui` |
| `.rpm` | `sudo dnf remove cyberghost-vpn-gui` |
| Arch package | `sudo pacman -R cyberghost-vpn-gui` |
| AppImage | **Help & About → Remove system components**, then delete the file |

## ❓ FAQ

<details>
<summary><b>Is this the official CyberGhost app?</b></summary>

No. It is an unofficial, open-source app built on top of the official CyberGhost Linux
CLI, which it bundles unmodified. CyberGhost is a trademark of its owner.
</details>

<details>
<summary><b>What does it install on my system?</b></summary>

What any VPN needs on Linux: `openvpn`, `wireguard-tools`, `nftables` and `polkit` from
your distribution, the CyberGhost CLI in `/usr/local/cyberghost` (where the CLI expects
to be) and a small helper that lets you connect without a terminal or password. An
existing official CyberGhost CLI installation is kept.
</details>

<details>
<summary><b>Can I still reach my printer or NAS with the kill switch on?</b></summary>

Yes: turn on **Allow access to devices on the local network** in **Privacy settings**.
DNS queries to LAN resolvers stay blocked, so your lookups never leak.
</details>

<details>
<summary><b>Does it get along with my other VPNs?</b></summary>

Mostly. Connecting to CyberGhost ends other OpenVPN and WireGuard tunnels: that is how the
CyberGhost CLI works. When CyberGhost is not connected, disconnecting or uninstalling
leaves your other VPNs alone.
</details>

<details>
<summary><b>What is not supported?</b></summary>

The CyberGhost Linux CLI has no IKEv2, no dedicated IP, gaming or NoSpy servers, no split
tunneling and no content blocker, so the app can't offer them. Only x86_64 is supported.
</details>

<details>
<summary><b>How do I remove this computer from my CyberGhost account?</b></summary>

Logging out removes your password and session but keeps the device registration. To
remove the device, use your account page on the CyberGhost website.
</details>

<details>
<summary><b>Something is wrong. Where do I look?</b></summary>

**Help & About** shows the state of every component, has a **Repair installation**
button and shows the session and OpenVPN logs. If that doesn't help,
[open an issue](https://github.com/fradinni/cyberghost-vpn-linux/issues).
</details>

<details>
<summary><b>On Arch, pacman says files already exist</b></summary>

This happens when you ran the AppImage setup before. The universal installer handles it;
by hand:

```bash
sudo pacman -U --overwrite '/usr/libexec/cyberghost-vpn-gui/*' \
  --overwrite /usr/share/polkit-1/actions/org.cgvpn.gui.policy \
  cyberghost-vpn-gui-1.0.0-1-x86_64.pkg.tar.zst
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
  The app is MIT licensed; the bundled CyberGhost CLI is proprietary software of CyberGhost S.R.L.<br>
  WireGuard is a registered trademark of Jason A. Donenfeld.</sub>
</p>
