# Development

How to build, run and test CipherGhost. For the design, see
[How it works](architecture.md); for publishing a version, see [Releasing](releasing.md).

- [Requirements](#requirements)
- [Building](#building)
- [The bundled CLI](#the-bundled-cli)
- [Running in development](#running-in-development)
- [Tests](#tests)
- [Project layout](#project-layout)

## Requirements

- Node 20+ and Rust 1.92 or newer.
- `curl`, plus `unzip` (or `python3`), to download the official CLI.
- podman or docker for the container build, or, for `--native` builds, the
  `webkit2gtk-4.1` and `appindicator` development packages.
- Inkscape, only to regenerate the icons (`npm run icons`).

## Building

```bash
npm install
npm run dist                    # everything, built in an Ubuntu 22.04 container (podman or docker)
bash scripts/build.sh --native  # or with the host toolchain
```

The packages, the AppImage, the universal installer, `SHA256SUMS` and `BUILDINFO` land in
`release/`. `BUILDINFO` records the GUI commit and the bundled CLI version and checksums.

### Uninstaller tests

After building, `scripts/test-uninstall.sh` checks the uninstaller in disposable containers
(one each for the `.deb`, `.rpm`, Arch package and AppImage, using podman or docker). It
installs the artifact, removes it through the package manager, the universal installer and
the shared uninstaller, then compares filesystem snapshots (paths, types, modes, owners and
symlink targets) to fail on anything left behind, and checks that the package database no
longer knows the package. Malformed manifests, symlinks, existing official CLI installs,
old AppImage layouts, upgrades and the installer fallback paths are covered. The host
filesystem is not modified or relabelled: the repository and the selected artifact are
mounted read-only, SELinux confinement is disabled for the container and there is no
network inside. The images are pinned by digest (override with `TEST_UBUNTU_IMAGE`,
`TEST_FEDORA_IMAGE` and `TEST_ARCH_IMAGE`). Run selected cases with
`scripts/test-uninstall.sh deb rpm` for example.

The container build targets glibc 2.35, so the binaries run on Ubuntu 22.04 and newer and
on every current Fedora, Debian or Arch release. openSUSE/zypper is not supported or tested
yet.

## The bundled CLI

The app bundles the official CyberGhost Linux CLI ("the CLI"). It is proprietary and is not
committed to this repository. By default every build runs `scripts/fetch-cli.sh`, which
downloads the official package from <https://www.cyberghostvpn.com/download-linux> and
extracts it into `vendor/cli`. The zip is cached in `build/cli-download` and downloaded
again when the vendor publishes a new version.

The CLI runs as root, so every build checks it against the pins in `scripts/cli.sha256`
(`<version> <zip sha256> <binary sha256>`) and fails on a mismatch or an unknown version.
When the vendor publishes a new CLI, check it, run one build with
`CIPHERGHOST_CLI_ACCEPT_NEW=1` (it prints the line to add) and commit the new pin.
`CIPHERGHOST_CLI_SHA256=<sha>` still overrides the pin for a zip.

### Offline builds

Offline builds take the CLI from a local copy instead of the website:

```bash
CIPHERGHOST_CLI_ZIP=~/Downloads/cyberghostvpn-linux-x86_64-1.6.0.zip bash scripts/build.sh  # the official zip
CIPHERGHOST_CLI_DIR=/path/to/cyberghostvpn-linux-x86_64-1.6.0/cyberghost bash scripts/build.sh  # an extracted package
bash scripts/build.sh --offline   # can be combined with --native
```

`--offline` (or `CIPHERGHOST_OFFLINE=1`) uses the newest zip in `build/cli-download`, then
`~/Desktop/cyberghostvpn-linux-x86_64-*/cyberghost` or `/usr/local/cyberghost`, then the
CLI already in `vendor/cli`. An installed `/usr/local/cyberghost` is skipped
when its `openvpn/` directory is root-only (the official installer makes it so): the
build refuses an incomplete CLI.

Only the CLI is fetched offline: the container build still needs network access for its
image, crates and npm packages, unless those are already cached.

## Running in development

```bash
CIPHERGHOST_PAYLOAD_DIR=$PWD/build/payload npx tauri dev   # real backend
npx vite                                             # UI only, in a browser, with a mocked backend
```

The mocked UI takes its scenario from the URL, for example
`http://localhost:1420/?screen=main&phase=connected&theme=light`. Other parameters:
`screen=setup|login`, `theme=system|dark|light`, `blocked=1`, `ks=1`, `fail=1`, `warn=…`,
`drop=8`, `savefail=1`. The layout follows the width of the window: below 760 px it shows
one column (home, with the location list on top of it when opened), above that home and
the location list side by side. Resize the browser to see both.

## Tests

- `cargo test` in `helper/` and in `src-tauri/`. The helper tests check every kill switch
  ruleset with `nft -c` inside an unprivileged user namespace (`unshare -rn`) when `nft`
  is installed.
- `cargo test -- --ignored live_cli` in `src-tauri/` checks the parsers against the real
  CLI and your account, and `cargo test -- --ignored live_city_index` builds a full city
  index with it (a few minutes).
- Builds use `--locked`: update the `Cargo.lock` files when you change a `Cargo.toml`.

### Live connection test

`scripts/connect-test.sh` connects through the installed helper with WireGuard, OpenVPN
UDP and OpenVPN TCP (or only the ones you name), with the kill switch on. For each one it
checks:

- the tunnel interface, that the public IP changed, and DNS;
- that traffic forced out of the physical interface is blocked;
- IPv6 blocking (when you have IPv6) and the traffic counters.

Then it disconnects and checks that everything is undone.

It needs the installed app, a logged-in account and an active desktop session. It ends
other OpenVPN and WireGuard tunnels, like the CLI does when it connects.
`CIPHERGHOST_TEST_COUNTRY=nl` picks another country (default `de`).

## Project layout

```
src/                React UI (home, locations, settings, login, setup); brand name in src/lib/brand.ts
src-tauri/          Tauri backend: CLI wrapper and parser, VPN state monitor, tray, settings
helper/             Privileged helper (Rust, runs as root through pkexec)
system/             polkit policy, system-setup.sh (used by the AppImage setup and the packages)
packaging/          desktop entry, AppStream metainfo, maintainer scripts, container, installer
scripts/            build, payload, icons, package scripts, installer generator, version bump,
                    release notes, local release, live connection test
docs/               documentation, README header and screenshots
.github/workflows/  CI checks, release, version bump
```
