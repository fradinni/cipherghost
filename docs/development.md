# Development

How to build, run and test CyberGhost VPN for Linux. For the design, see
[How it works](architecture.md); for publishing a version, see [Releasing](releasing.md).

- [Requirements](#requirements)
- [Building](#building)
- [The bundled CLI](#the-bundled-cli)
- [Running in development](#running-in-development)
- [Tests](#tests)
- [Project layout](#project-layout)

## Requirements

- Node 20+ and Rust 1.92 or newer.
- `curl`, plus `unzip` (or `python3`), to download the CyberGhost CLI.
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

The container build targets glibc 2.35, so the binaries run on Ubuntu 22.04 and newer and
on every current Fedora, Debian, Arch or openSUSE release.

## The bundled CLI

The CLI is proprietary and is not committed to this repository. By default every build
runs `scripts/fetch-cli.sh`, which downloads the official package from
<https://www.cyberghostvpn.com/download-linux> and extracts it into
`vendor/cyberghost-cli`. The zip is cached in `build/cli-download` and downloaded again
when CyberGhost publishes a new version.

The CLI runs as root, so every build checks it against the pins in `scripts/cli.sha256`
(`<version> <zip sha256> <binary sha256>`) and fails on a mismatch or an unknown version.
When CyberGhost publishes a new CLI, check it, run one build with
`CGVPN_CLI_ACCEPT_NEW=1` (it prints the line to add) and commit the new pin.
`CGVPN_CLI_SHA256=<sha>` still overrides the pin for a zip.

### Offline builds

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
build refuses an incomplete CLI.

Only the CLI is fetched offline: the container build still needs network access for its
image, crates and npm packages, unless those are already cached.

## Running in development

```bash
CGVPN_PAYLOAD_DIR=$PWD/build/payload npx tauri dev   # real backend
npx vite                                             # UI only, in a browser, with a mocked backend
```

The mocked UI takes its scenario from the URL, for example
`http://localhost:1420/?screen=main&phase=connected&expanded=1&theme=light`. Other
parameters: `screen=setup|login`, `blocked=1`, `ks=1`, `fail=1`, `warn=…`, `drop=8`,
`savefail=1`.

## Tests

- `cargo test` in `helper/` and in `src-tauri/`. The helper tests check every kill switch
  ruleset with `nft -c` inside an unprivileged user namespace (`unshare -rn`) when `nft`
  is installed.
- `cargo test -- --ignored live_cli` in `src-tauri/` checks the parsers against the real
  CLI and your account.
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
`CGVPN_TEST_COUNTRY=nl` picks another country (default `de`).

## Project layout

```
src/                React UI (connection panel, server browser, settings, login, setup)
src-tauri/          Tauri backend: CLI wrapper and parser, VPN state monitor, tray, settings
helper/             Privileged helper (Rust, runs as root through pkexec)
system/             polkit policy, system-setup.sh (used by the AppImage setup and the packages)
packaging/          desktop entry, AppStream metainfo, maintainer scripts, container, installer
scripts/            build, payload, icons, package scripts, installer generator, version bump,
                    release notes, local release, live connection test
docs/               documentation, README header and screenshots
.github/workflows/  CI checks, release, version bump
```
