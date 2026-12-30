# CyberGhost VPN for Linux (GUI)

A desktop app for CyberGhost VPN on Linux, modeled on the official Windows and macOS
clients (CyberGhost 8). It wraps the official **CyberGhost Linux CLI 1.6.0**, which it
**bundles**, so you don't need to download or install the CLI yourself.

> Unofficial project. CyberGhost is a trademark of its owner. You need a CyberGhost VPN
> subscription.

| Connected | Server browser | Settings |
|---|---|---|
| ![Connected](docs/screenshots/connected.png) | ![Expanded](docs/screenshots/expanded.png) | ![Settings](docs/screenshots/settings.png) |
| ![Disconnected](docs/screenshots/disconnected.png) | ![Cities, light theme](docs/screenshots/cities-light.png) | ![Login](docs/screenshots/login.png) |

## Features

- **Compact main window** with the big power ring, plus "Best location" or the location
  you chose.
  - When disconnected it shows your public IP and an "Unprotected" tag.
  - When connected it shows the VPN IP, data downloaded and uploaded (with live speed),
    the protocol and the time connected.
- **Expanded server browser**, opened with the round chevron button, the globe in the
  side rail, or "More servers…":
  - Categories: Favorites, All servers, For torrenting and For streaming (270 services).
  - Search, sort by name, distance or load, and drill down from country to city to server.
  - Star any location to make it a favorite. Click a row to select it, double-click (or
    use the yellow power button) to connect.
- **Best location** picks the CyberGhost country closest to you (from your IP location),
  then the city with the lowest load.
- **Protocols**: Automatic (WireGuard® with an OpenVPN fallback), WireGuard® only, or
  OpenVPN over UDP or TCP.
- **Automatic kill switch** (nftables). If the tunnel drops, all traffic is blocked; the
  app offers "Reconnect" or "Unblock connection". There is an option to allow LAN access.
- **Smart rules**:
  - Connect on launch, to the best, last or selected location, with an optional delay.
  - Reconnect automatically when the connection drops.
  - Connect when you join an unsecured Wi-Fi (through NetworkManager).
- **Tray icon** with a different icon for connected, connecting, disconnected and blocked
  (kill switch). Its menu lets you connect, disconnect, open the window or settings, and
  quit.
- **Desktop notifications** when the VPN connects, disconnects or drops. Closing the
  window keeps the app in the tray; quitting while connected asks whether to disconnect.
- **Launch at login**, optionally minimized. You can choose a dark or light theme (as on
  Windows) and switch between the custom title bar and the system one.
- **Help & About** shows the state of every component, a "Repair installation" button,
  and the session and OpenVPN logs.

## Downloads (`release/`)

| File | For |
|---|---|
| `CyberGhost_VPN-1.0.0-x86_64.AppImage` | Any distribution. Runs without installing; the first run does a one-time system setup. |
| `cyberghost-vpn-gui_1.0.0_amd64.deb` | Debian 12+, Ubuntu 22.04+, Linux Mint, Pop!_OS, … |
| `cyberghost-vpn-gui-1.0.0-1.x86_64.rpm` | Fedora, RHEL/Alma/Rocky 9 (EPEL), … |
| `cyberghost-vpn-gui-1.0.0-1-x86_64.pkg.tar.zst` | Arch Linux, Manjaro, EndeavourOS |
| `CyberGhost_VPN-1.0.0-linux-x86_64-setup.run` | Universal installer: picks the right package for your distribution, or falls back to the AppImage |
| `cyberghost-vpn-gui-1.0.0-linux-x86_64.tar.gz` | The same packages plus `install.sh`, as a plain archive |

### Installing

```bash
# Universal installer (asks for your password)
chmod +x CyberGhost_VPN-1.0.0-linux-x86_64-setup.run
./CyberGhost_VPN-1.0.0-linux-x86_64-setup.run            # install
./CyberGhost_VPN-1.0.0-linux-x86_64-setup.run --uninstall

# Or install a package directly
sudo apt install ./cyberghost-vpn-gui_1.0.0_amd64.deb       # Debian / Ubuntu
sudo dnf install ./cyberghost-vpn-gui-1.0.0-1.x86_64.rpm     # Fedora
sudo pacman -U cyberghost-vpn-gui-1.0.0-1-x86_64.pkg.tar.zst # Arch

# Or the AppImage
chmod +x CyberGhost_VPN-1.0.0-x86_64.AppImage && ./CyberGhost_VPN-1.0.0-x86_64.AppImage
```

The packages pull in `openvpn`, `wireguard-tools`, `nftables` and `polkit` through your
package manager. Installing a package also installs the bundled CyberGhost CLI to
`/usr/local/cyberghost`, the location the CLI expects. An existing official
installation is kept.

The first time you open the app, log in with your CyberGhost username and password. The
app runs the CLI's own `--setup`, which registers this computer as a device.

## Standalone or not?

The CLI is a self-contained PyInstaller binary, so the app ships it and you never install
it separately. A few things still have to live on the system, because a VPN tunnel needs
root and kernel features:

- the **`openvpn`** and **`wireguard-tools`** binaries, which the CLI runs as root;
- the CLI itself at `/usr/local/cyberghost`: the path is hardcoded in the CLI, which also
  writes per-device certificates there;
- a small **privileged helper** with a **polkit policy**, so the desktop session can
  connect without a terminal or `sudo`.

The distribution packages install all of this automatically. The AppImage runs a
one-time "System setup" screen instead: you click **Install components**, enter your
administrator password once, and it installs the same pieces (including the
distribution packages, via apt, dnf, pacman or zypper). **Help & About → Remove system
components** undoes it.

## How it works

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
            └─ applies or removes the nftables kill switch (table inet cgvpn_killswitch)
```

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
    no root needed.
- **Output buffering**: on a pipe the CLI holds its output until it exits. The helper
  runs it on a pseudo-terminal so connection steps show up live.
- **Home directory**: the CLI hardcodes `/home/<user>/.cyberghost` for its configuration.

**Security**: the polkit rule lets the logged-in desktop user connect and disconnect
without a password, as NetworkManager does for VPNs. Inactive and remote sessions need
administrator authentication. The helper only runs the root-owned CLI (it checks
ownership and permissions first), never takes free-form commands, and always acts on the
calling user's own configuration.

## Building

Requirements:

- Node 20+ and Rust (stable).
- Inkscape, only to regenerate the icons.
- `curl`, plus `unzip` (or `python3`). The CLI is proprietary and is not committed to this
  repository. By default every build runs `scripts/fetch-cli.sh`, which downloads the
  official package from <https://www.cyberghostvpn.com/download-linux> and extracts it
  into `vendor/cyberghost-cli`. The zip is cached in `build/cli-download` and downloaded
  again when CyberGhost publishes a new version. Set `CGVPN_CLI_SHA256` to make the build
  fail unless the zip has that checksum.

```bash
npm install
npm run dist                    # everything, built in an Ubuntu 22.04 container (podman or docker)
bash scripts/build.sh --native  # or with the host toolchain (needs webkit2gtk-4.1 and appindicator dev packages)
```

Offline builds take the CLI from a local copy instead of the website:

```bash
CGVPN_CLI_ZIP=~/Downloads/cyberghostvpn-linux-x86_64-1.6.0.zip bash scripts/build.sh  # the official zip
CGVPN_CLI_DIR=/path/to/cyberghostvpn-linux-x86_64-1.6.0/cyberghost bash scripts/build.sh  # an extracted package
bash scripts/build.sh --offline   # can be combined with --native
```

`--offline` (or `CGVPN_OFFLINE=1`) uses the newest zip in `build/cli-download`, then
`~/Desktop/cyberghostvpn-linux-x86_64-*/cyberghost` or `/usr/local/cyberghost`, then the
CLI already in `vendor/cyberghost-cli`. Only the CLI is fetched offline: the container
build still needs network access for its image, crates and npm packages, unless those
are already cached.

The container build targets glibc 2.35, so the binaries run on Ubuntu 22.04 and newer and
on every current Fedora, Debian, Arch or openSUSE release.

Development:

```bash
CGVPN_PAYLOAD_DIR=$PWD/build/payload npx tauri dev   # real backend
npx vite                                             # UI only, in a browser, with a mocked backend:
#   http://localhost:1420/?screen=main&phase=connected&expanded=1&theme=light
```

Tests: `cargo test` in `helper/` and in `src-tauri/`. To check the parsers against the
real CLI and your account, run `cargo test -- --ignored live_cli` in `src-tauri/`.

## Layout

```
src/                React UI (connection panel, server browser, settings, login, setup)
src-tauri/          Tauri backend: CLI wrapper and parser, VPN state monitor, tray, settings
helper/             Privileged helper (Rust, runs as root through pkexec)
system/             polkit policy, system-setup.sh (used by the AppImage setup and the packages)
packaging/          desktop entry, AppStream metainfo, maintainer scripts, container, installer
scripts/            build, payload, icons, package scripts, installer generator
```

## Limitations

- x86_64 only (the CyberGhost CLI is x86_64 only).
- The CLI's own limits apply:
  - no IKEv2;
  - no dedicated IP, gaming or NoSpy server lists;
  - no split tunneling or content blocker.
- The CLI's `--stop` ends every OpenVPN process on the system, not only CyberGhost's.
- Logging out removes your password and the cached token but keeps the device
  registration. To remove the device, use your CyberGhost account page.
