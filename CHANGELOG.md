# Changelog

All notable changes to CyberGhost VPN for Linux. Versions follow
[semantic versioning](https://semver.org): `scripts/bump-version.sh patch|minor|major`
(or the "Bump version" workflow on GitHub) moves the entries below "Unreleased" into
a new release, or lists the commits since the last release when it is empty.

## [Unreleased]

## [1.0.0] - 2026-12-30

First release.

- Desktop app for CyberGhost VPN that bundles the official CyberGhost Linux CLI 1.6.0,
  downloaded from the CyberGhost website and checked against SHA-256 pins on every build.
- Compact main window with the power ring, public or VPN IP, live traffic, protocol and
  connection time; expanded server browser with favorites, torrenting and streaming
  servers, search, sorting and country, city and server drill-down.
- Best location from your IP location, then the city with the lowest load.
- WireGuard and OpenVPN (UDP or TCP), with an automatic WireGuard to OpenVPN fallback.
- nftables kill switch that stays on during reconnects, optional LAN access, and IPv6
  leak protection.
- Smart rules: connect on launch, automatic reconnection, connect on unsecured Wi-Fi.
- Tray icon and menu, desktop notifications, launch at login, dark and light themes.
- Privileged helper authorised by polkit, so connecting needs no terminal or `sudo`.
- AppImage, .deb, .rpm, Arch package and a universal installer.
