#!/bin/bash
# Builds every release artifact into release/:
#   AppImage, .deb, .rpm, Arch .pkg.tar.zst and a self-extracting installer.
#
# Usage:
#   scripts/build.sh                 build inside a podman/docker Ubuntu 22.04 container (recommended)
#   scripts/build.sh --native        build with the host toolchain
#   scripts/build.sh --offline       use a local CyberGhost CLI instead of downloading it
#                                    (see scripts/fetch-cli.sh; combines with --native)
#   BUNDLES=deb,appimage scripts/build.sh --native
set -euo pipefail
cd "$(dirname "$0")/.."
ROOT=$PWD
MODE=container
for arg in "$@"; do
	case "$arg" in
		--native) MODE=native ;;
		--offline) export CGVPN_OFFLINE=1 ;;
		*) echo "unknown option: $arg" >&2; exit 1 ;;
	esac
done
BUNDLES=${BUNDLES:-deb,rpm,appimage,pacman}
VERSION=$(node -p "require('./package.json').version")
OUT=$ROOT/release

finalize() {
	echo "==> Installer"
	bash scripts/make-installer.sh "$VERSION"
	(cd "$OUT" && sha256sum ./*.deb ./*.rpm ./*.AppImage ./*.pkg.tar.zst ./*.run ./*.tar.gz 2>/dev/null | sed 's#\./##' > SHA256SUMS) || true
	echo "Done. Artifacts in release/:"
	ls -la "$OUT"
}

if [ "$MODE" = container ]; then
	ENGINE=${CONTAINER_ENGINE:-$(command -v podman || command -v docker || true)}
	if [ -z "$ENGINE" ]; then
		echo "podman or docker is required for the container build (or use --native)" >&2
		exit 1
	fi
	# Download the CLI on the host; the container reuses vendor/cyberghost-cli.
	bash scripts/prepare-payload.sh --vendor-only
	"$ENGINE" build -t cgvpn-gui-builder -f packaging/container/Containerfile packaging/container
	"$ENGINE" run --rm \
		-v "$ROOT":/src:Z -w /src \
		-v cgvpn-cargo-registry:/root/.cargo/registry \
		-e CARGO_TARGET_DIR=/src/build/target-container \
		-e BUNDLES="$BUNDLES" \
		-e npm_config_cache=/src/build/npm-cache \
		-e CGVPN_SKIP_FINAL=1 \
		-e CGVPN_SKIP_FETCH=1 \
		cgvpn-gui-builder bash scripts/build.sh --native
	CARGO_TARGET_DIR="$ROOT/build/target-container" bash scripts/build-arch-pkg.sh || echo "warning: Arch package not built"
	finalize
	exit 0
fi

TARGET_DIR=${CARGO_TARGET_DIR:-$ROOT/src-tauri/target}
export CARGO_TARGET_DIR="$TARGET_DIR"

echo "==> Package scripts"
bash scripts/gen-package-scripts.sh

echo "==> Helper"
cargo build --release --manifest-path helper/Cargo.toml
export CGVPN_HELPER_BIN="$TARGET_DIR/release/cyberghost-vpn-helper"

echo "==> Payload"
bash scripts/prepare-payload.sh

echo "==> Frontend dependencies"
if [ ! -d node_modules/@tauri-apps/cli ]; then
	npm ci --no-audit --no-fund
fi

echo "==> Tauri bundles ($BUNDLES)"
BUNDLE_DIR=$TARGET_DIR/release/bundle
rm -rf "$BUNDLE_DIR"
npx tauri build --bundles "$BUNDLES"

echo "==> Collecting artifacts"
rm -rf "$OUT"
mkdir -p "$OUT"
find "$BUNDLE_DIR" -maxdepth 2 -type f \( -name '*.deb' -o -name '*.rpm' -o -name '*.AppImage' -o -name '*.pkg.tar.zst' -o -name 'PKGBUILD' \) -print0 |
	while IFS= read -r -d '' f; do
		case "$f" in
			*.deb) dest="cyberghost-vpn-gui_${VERSION}_amd64.deb" ;;
			*.rpm) dest="cyberghost-vpn-gui-${VERSION}-1.x86_64.rpm" ;;
			*.AppImage) dest="CyberGhost_VPN-${VERSION}-x86_64.AppImage" ;;
			*.pkg.tar.zst) dest="cyberghost-vpn-gui-${VERSION}-1-x86_64.pkg.tar.zst" ;;
			*/PKGBUILD) dest="PKGBUILD" ;;
		esac
		cp -f "$f" "$OUT/$dest"
		echo "  $dest"
	done
chmod +x "$OUT"/*.AppImage 2>/dev/null || true

if [ "${CGVPN_SKIP_FINAL:-0}" != 1 ]; then
	bash scripts/build-arch-pkg.sh || echo "warning: Arch package not built"
	finalize
fi
