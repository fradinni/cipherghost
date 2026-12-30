# Changelog

All notable changes to CipherGhost. Versions follow
[semantic versioning](https://semver.org): `scripts/bump-version.sh patch|minor|major`
(or the "Bump version" workflow on GitHub) moves the entries below "Unreleased" into
a new release, or lists the commits since the last release when it is empty.

## [Unreleased]

## [1.0.0] - 2026-12-30

First release of CipherGhost, a desktop app for the CyberGhost VPN service that bundles
the official Linux CLI 1.6.0, downloaded from the vendor's website and checked against
SHA-256 pins on every build.

- Its own look: masked ghost logo, app and tray icons, a mint accent colour, and a
  "System" theme that follows the desktop (the default), or dark or light.
- One window that adapts to its width: home and the location list side by side, or one
  column in a narrow window.
- Home: a status card (not protected, connecting, protected, traffic blocked) with the
  location, a single Connect / Disconnect button, Reconnect and Unblock when the kill
  switch is blocking traffic, and the IP address with a copy button. Below it, the traffic
  of the last minute, quick connect to the best location, favorites and recent locations,
  and the protection settings (kill switch and local network access can be switched there).
- Locations: one search for countries, cities and streaming services; tabs for All,
  Favorites, P2P and Streaming; countries and cities open in place; a Connect button on
  every row; each country shows its cities, servers and average load; sort by name,
  distance or load.
- City search and country load come from a city index built in the background and kept
  on disk (see docs/architecture.md).
- Best location from your IP location, then the city with the lowest load.
- WireGuard and OpenVPN (UDP or TCP), with an automatic WireGuard to OpenVPN fallback.
- nftables kill switch that stays on during reconnects, covers containers and VMs,
  optional LAN access, and IPv6 leak protection.
- Smart rules: connect on launch, automatic reconnection, connect on unsecured Wi-Fi.
- Keyboard: Ctrl+F search, Ctrl+, settings, Ctrl+Enter connect or disconnect, Esc back;
  arrow keys, Enter and F in the location list.
- Settings in one view with grouped sections.
- Tray icon and menu, desktop notifications, launch at login.
- Privileged helper authorised by polkit, so connecting needs no terminal or `sudo`.
- AppImage, .deb, .rpm, Arch package and a universal installer.
