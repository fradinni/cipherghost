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
  app offers "Reconnect" or "Unblock connection". Traffic stays blocked while it
  reconnects: only root-owned processes (the CLI, OpenVPN, WireGuard) and the local DNS
  resolver can get out. Forwarded traffic (containers, VMs, hotspot clients) is covered
  too. There is an option to allow LAN access; DNS queries to LAN resolvers stay blocked
  even then.
- **IPv6 leak protection**: while connected, IPv6 traffic outside the tunnel is rejected
  (the CyberGhost tunnels are IPv4 only).
- **Smart rules**:
  - Connect on launch, to the best, last or selected location, with an optional delay.
  - Reconnect automatically when the connection drops or a WireGuard tunnel stops
    responding: up to 4 attempts (after 3, 10, 30 and 60 s), only while a network is
    available.
  - Connect when you join an unsecured Wi-Fi (through NetworkManager).
- **Tray icon** with a different icon for connected, connecting, disconnected and blocked
  (kill switch). Its menu lets you connect, disconnect, unblock the internet when the kill
  switch blocks it, open the window or settings, and quit.
- **Desktop notifications** when the VPN connects, disconnects or drops. Closing the
  window keeps the app in the tray; quitting while connected asks whether to disconnect.
- **Launch at login**, optionally minimized. You can choose a dark or light theme (as on
  Windows) and switch between the custom title bar and the system one.
- **Help & About** shows the state of every component, a "Repair installation" button,
  and the session and OpenVPN logs.

## Downloads

Every release on the GitHub releases page has these files (a local build puts them in
`release/`):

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

The installer also takes `--help`. On Arch, if you ran the AppImage setup before, pacman
refuses to overwrite the helper and polkit policy it installed. The universal installer
handles this; by hand:

```bash
sudo pacman -U --overwrite '/usr/libexec/cyberghost-vpn-gui/*' \
  --overwrite /usr/share/polkit-1/actions/org.cgvpn.gui.policy \
  cyberghost-vpn-gui-1.0.0-1-x86_64.pkg.tar.zst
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
            ├─ applies or removes the nftables kill switch (table inet cgvpn_killswitch)
            │    and the IPv6 guard (table inet cgvpn_v6guard)
            └─ one operation at a time (lock in /run/cyberghost-vpn-gui); a disconnect
                 cancels a running connect
```

The kill switch has three states, each loaded atomically with one `nft -f`:

- **connecting**: everything is dropped except root-owned sockets (the CLI, OpenVPN,
  wg-quick) and the local DNS resolver (`systemd-resolve`, `dnsmasq`);
- **connected**: only the tunnel interface and the packets to the VPN server (its address,
  or the WireGuard fwmark) leave the machine;
- **blocked**: after a drop or a failed reconnect, nothing leaves except DHCP, neighbour
  discovery and, if allowed, the LAN.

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

**Security**: the polkit rule lets the logged-in desktop user connect and disconnect
without a password, as NetworkManager does for VPNs. Inactive and remote sessions need
administrator authentication. The helper only runs the root-owned CLI (it checks the
ownership and permissions of the binary and every parent directory first), never takes
free-form commands, and always acts on the calling user's own configuration: it refuses
a `/home/<user>` or `~/.cyberghost` that is a symlink or not owned by the user, and drops
root's supplementary groups before touching user files.

## Building

Requirements:

- Node 20+ and Rust 1.92 or newer.
- Inkscape, only to regenerate the icons.
- `curl`, plus `unzip` (or `python3`). The CLI is proprietary and is not committed to this
  repository. By default every build runs `scripts/fetch-cli.sh`, which downloads the
  official package from <https://www.cyberghostvpn.com/download-linux> and extracts it
  into `vendor/cyberghost-cli`. The zip is cached in `build/cli-download` and downloaded
  again when CyberGhost publishes a new version.
- The CLI runs as root, so every build checks it against the pins in
  `scripts/cli.sha256` (`<version> <zip sha256> <binary sha256>`) and fails on a mismatch
  or an unknown version. When CyberGhost publishes a new CLI, check it, run one build with
  `CGVPN_CLI_ACCEPT_NEW=1` (it prints the line to add) and commit the new pin.
  `CGVPN_CLI_SHA256=<sha>` still overrides the pin for a zip. `release/BUILDINFO` records
  the GUI commit and the bundled CLI version and checksums.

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
CLI already in `vendor/cyberghost-cli`. An installed `/usr/local/cyberghost` is skipped
when its `openvpn/` directory is root-only (the official installer makes it so): the
build refuses an incomplete CLI. Only the CLI is fetched offline: the container
build still needs network access for its image, crates and npm packages, unless those
are already cached.

The container build targets glibc 2.35, so the binaries run on Ubuntu 22.04 and newer and
on every current Fedora, Debian, Arch or openSUSE release.

Development:

```bash
CGVPN_PAYLOAD_DIR=$PWD/build/payload npx tauri dev   # real backend
npx vite                                             # UI only, in a browser, with a mocked backend:
#   http://localhost:1420/?screen=main&phase=connected&expanded=1&theme=light
#   more scenarios: screen=setup|login, blocked=1, ks=1, fail=1, warn=…, drop=8, savefail=1
```

Tests: `cargo test` in `helper/` and in `src-tauri/`. The helper tests check every kill
switch ruleset with `nft -c` inside an unprivileged user namespace (`unshare -rn`) when
`nft` is installed. To check the parsers against the real CLI and your account, run
`cargo test -- --ignored live_cli` in `src-tauri/`. Builds use `--locked`: update the
`Cargo.lock` files when you change a `Cargo.toml`.

Live connection test: `scripts/connect-test.sh` connects through the installed helper
with WireGuard, OpenVPN UDP and OpenVPN TCP (or only the ones you name), with the kill
switch on. For each one it checks the tunnel interface, that the public IP changed, DNS,
that traffic forced out of the physical interface is blocked, IPv6 blocking (when you
have IPv6) and the traffic counters. Then it disconnects and checks that everything is
undone. It needs the installed app, a logged-in account and an active desktop session.
It ends other OpenVPN and WireGuard tunnels, like the CLI does when it connects.
`CGVPN_TEST_COUNTRY=nl` picks another country (default `de`).

## Releasing

The version lives in `package.json`, `src-tauri/Cargo.toml`, `src-tauri/tauri.conf.json`,
the AppStream metainfo, `CHANGELOG.md` and the file names in this README.
`scripts/bump-version.sh` updates all of them together:

```bash
scripts/bump-version.sh patch          # or minor, major, or an explicit 1.2.3
scripts/bump-version.sh minor --summary "One paragraph for the release notes."
scripts/bump-version.sh --check        # every version field agrees (CI runs this)
git push origin main                   # publishes the release (built by GitHub Actions)
```

To build and publish without GitHub Actions, see
[Releasing from your machine](#releasing-from-your-machine).

The new `CHANGELOG.md` entry is the "Unreleased" section when it has content, otherwise
the commit subjects since the last release. The script commits the result as
`Release vX.Y.Z`; edit the entry with `git commit --amend` before pushing if you want to.
The privileged helper has its own version in `helper/Cargo.toml`: bump it by hand when its
interface changes, so that installed apps ask to update it.

GitHub Actions:

- **CI** (`.github/workflows/ci.yml`), on every push and pull request: version fields,
  shellcheck, TypeScript type check and frontend build, then clippy and the tests of the
  helper and the backend. It skips changes that only touch docs.
- **Release** (`.github/workflows/release.yml`), when a push to `main` changes the version
  in `package.json` and that version has no release yet: builds every package in the
  Ubuntu 22.04 container, checks them, and publishes the `vX.Y.Z` tag and GitHub release
  with the notes from `scripts/release-notes.sh`: what the app is, the changelog entry,
  downloads, install commands, the bundled CLI and the SHA-256 sums. You can also start it
  by hand (Actions → Release → Run workflow) to publish the current version.
- **Bump version** (`.github/workflows/bump.yml`), started by hand (Actions → Bump version
  → Run workflow, choose patch, minor or major): runs `scripts/bump-version.sh` on `main`,
  pushes the commit and runs the release.

### Releasing from your machine

`scripts/release-local.sh` does the same as the Bump version and Release workflows, but
builds the packages and the AppImage on your machine, so the release uses no GitHub
Actions minutes. It needs podman or docker (or `--native`), push access to `origin` and
the GitHub CLI logged in (`gh auth login`).

```bash
scripts/release-local.sh patch                 # or minor, major, 1.2.3; npm run release -- patch
scripts/release-local.sh minor --summary "One paragraph for the release notes."
scripts/release-local.sh                       # build and publish the current version
scripts/release-local.sh patch --no-publish    # bump, build and check only: nothing is pushed
scripts/release-local.sh --skip-build          # publish the build already in release/
```

It runs from an up-to-date `main` with a clean working tree, then:

1. bumps the version and commits `Release vX.Y.Z` (`scripts/bump-version.sh`);
2. builds every package in the Ubuntu 22.04 container (`scripts/build.sh`; `--native` and
   `--offline` are passed on);
3. checks the artifacts, `SHA256SUMS` and that `BUILDINFO` names this commit, and writes
   the release notes to `build/release-notes.md`;
4. asks for confirmation (`--yes` skips it), pushes `main` and the `vX.Y.Z` tag in one
   atomic push and creates the GitHub release with the same files and notes as the workflow.

Because the tag arrives with the commit, the Release workflow started by that push sees
that the version is already tagged and stops after its short check, without building. CI
still runs on the push as usual. When a step fails after the bump, the release commit
stays local: fix the problem and run `scripts/release-local.sh` again without a version
to resume, or drop the commit with `git reset --hard HEAD~1`. If only the GitHub release
creation failed, `scripts/release-local.sh --skip-build` retries it with the same build.

## Layout

```
src/                React UI (connection panel, server browser, settings, login, setup)
src-tauri/          Tauri backend: CLI wrapper and parser, VPN state monitor, tray, settings
helper/             Privileged helper (Rust, runs as root through pkexec)
system/             polkit policy, system-setup.sh (used by the AppImage setup and the packages)
packaging/          desktop entry, AppStream metainfo, maintainer scripts, container, installer
scripts/            build, payload, icons, package scripts, installer generator, version bump,
                    release notes, local release, live connection test
.github/workflows/  CI checks, release, version bump
```

## Limitations

- x86_64 only (the CyberGhost CLI is x86_64 only).
- The CLI's own limits apply:
  - no IKEv2;
  - no dedicated IP, gaming or NoSpy server lists;
  - no split tunneling or content blocker.
- The CLI's `--connect` and `--stop` end every OpenVPN process and take down every
  WireGuard interface on the system, not only CyberGhost's. The app (disconnect,
  uninstall) only calls `--stop` when a CyberGhost tunnel is up, so other VPNs are left
  alone when CyberGhost is not connected; connecting still ends them.
- Logging out removes your password and the cached token but keeps the device
  registration. To remove the device, use your CyberGhost account page.
