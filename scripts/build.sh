#!/bin/bash
# Builds every release artifact into release/:
#   AppImage, .deb, .rpm, Arch .pkg.tar.zst and a self-extracting installer,
#   plus SHA256SUMS and BUILDINFO (versions and checksums of what went in).
#
# Usage:
#   scripts/build.sh                 build inside a podman/docker Ubuntu 22.04 container (recommended)
#   scripts/build.sh --native        build with the host toolchain
#   scripts/build.sh --offline       use a local copy of the official CLI instead of downloading it
#                                    (see scripts/fetch-cli.sh; combines with --native)
#   BUNDLES=deb,appimage scripts/build.sh --native
set -euo pipefail
cd "$(dirname "$0")/.."
ROOT=$PWD
MODE=container
for arg in "$@"; do
	case "$arg" in
		--native) MODE=native ;;
		--offline) export CIPHERGHOST_OFFLINE=1 ;;
		*) echo "unknown option: $arg" >&2; exit 1 ;;
	esac
done
BUNDLES=${BUNDLES:-deb,rpm,appimage,pacman}
VERSION=$(node -p "require('./package.json').version")
OUT=$ROOT/release
# Timestamps of the payload and installer archives: the last commit.
SOURCE_DATE_EPOCH=${SOURCE_DATE_EPOCH:-$(git log -1 --format=%ct 2>/dev/null || date +%s)}
export SOURCE_DATE_EPOCH

# Rootful docker runs the container build as the host's root: give the files it
# creates back to the owner of the mounted repository. With rootless podman
# that owner is root inside the container, and nothing needs to change.
restore_owner() {
	local owner
	owner=$(stat -c %u:%g "$ROOT") || return 0
	case "$owner" in 0:*) return 0 ;; esac
	find "$ROOT" -xdev \( ! -user "${owner%:*}" -o ! -group "${owner#*:}" \) \
		-exec chown -h "$owner" {} + 2>/dev/null || true
}
if [ "${CIPHERGHOST_IN_CONTAINER:-0}" = 1 ] && [ "$(id -u)" -eq 0 ]; then
	trap restore_owner EXIT
fi

# release/BUILDINFO: the commit and the official CLI that was bundled
# (scripts/fetch-cli.sh checks it against scripts/cli.sha256).
write_buildinfo() {
	local commit cli_version zip_sum
	commit=$(git rev-parse HEAD 2>/dev/null || echo unknown)
	if [ "$commit" != unknown ] && ! git diff --quiet HEAD -- 2>/dev/null; then
		commit="$commit-dirty"
	fi
	cli_version=$(tr -d '[:space:]' < vendor/cli/version)
	zip_sum=$(awk -v v="$cli_version" '$1 == v { print $2; exit }' scripts/cli.sha256)
	{
		echo "GUI $VERSION $commit"
		echo "SOURCE_DATE_EPOCH $SOURCE_DATE_EPOCH"
		echo "CLI $cli_version ${zip_sum:-unpinned} cyberghostvpn-linux-x86_64-$cli_version.zip"
		echo "CLI-BINARY $cli_version $(sha256sum vendor/cli/cyberghostvpn | cut -d' ' -f1) cyberghostvpn"
	} > "$OUT/BUILDINFO"
}

finalize() {
	echo "==> Installer"
	bash scripts/make-installer.sh "$VERSION"
	write_buildinfo
	(cd "$OUT" && sha256sum ./*.deb ./*.rpm ./*.AppImage ./*.pkg.tar.zst ./*.run ./*.tar.gz ./BUILDINFO 2>/dev/null | sed 's#\./##' > SHA256SUMS) || true
	echo "Done. Artifacts in release/:"
	ls -la "$OUT"
}

if [ "$MODE" = container ]; then
	ENGINE=${CONTAINER_ENGINE:-$(command -v podman || command -v docker || true)}
	if [ -z "$ENGINE" ]; then
		echo "podman or docker is required for the container build (or use --native)" >&2
		exit 1
	fi
	# Download the CLI on the host; the container reuses vendor/cli.
	bash scripts/prepare-payload.sh --vendor-only
	"$ENGINE" build -t cipherghost-builder -f packaging/container/Containerfile packaging/container
	"$ENGINE" run --rm \
		-v "$ROOT":/src:z -w /src \
		-v cipherghost-cargo-registry:/root/.cargo/registry \
		-v cipherghost-tauri-cache:/root/.cache/tauri \
		-e CARGO_TARGET_DIR=/src/build/target-container \
		-e BUNDLES="$BUNDLES" \
		-e npm_config_cache=/src/build/npm-cache \
		-e SOURCE_DATE_EPOCH \
		-e CIPHERGHOST_IN_CONTAINER=1 \
		-e CIPHERGHOST_SKIP_FINAL=1 \
		-e CIPHERGHOST_SKIP_FETCH=1 \
		cipherghost-builder bash scripts/build.sh --native
	CARGO_TARGET_DIR="$ROOT/build/target-container" bash scripts/build-arch-pkg.sh || echo "warning: Arch package not built"
	finalize
	exit 0
fi

TARGET_DIR=${CARGO_TARGET_DIR:-$ROOT/src-tauri/target}
export CARGO_TARGET_DIR="$TARGET_DIR"

echo "==> Package scripts"
bash scripts/gen-package-scripts.sh

echo "==> Helper"
cargo build --locked --release --manifest-path helper/Cargo.toml
export CIPHERGHOST_HELPER_BIN="$TARGET_DIR/release/cipherghost-helper"

echo "==> Payload"
bash scripts/prepare-payload.sh

echo "==> Frontend dependencies"
if [ ! -d node_modules/@tauri-apps/cli ]; then
	npm ci --no-audit --no-fund
fi

echo "==> Tauri bundles ($BUNDLES)"
BUNDLE_DIR=$TARGET_DIR/release/bundle
rm -rf "$BUNDLE_DIR"
# everything after -- goes to cargo build
npx tauri build --bundles "$BUNDLES" -- --locked

echo "==> Collecting artifacts"
rm -rf "$OUT"
mkdir -p "$OUT"
find "$BUNDLE_DIR" -maxdepth 2 -type f \( -name '*.deb' -o -name '*.rpm' -o -name '*.AppImage' -o -name '*.pkg.tar.zst' \) -print0 |
	while IFS= read -r -d '' f; do
		case "$f" in
			*.deb) dest="cipherghost_${VERSION}_amd64.deb" ;;
			*.rpm) dest="cipherghost-${VERSION}-1.x86_64.rpm" ;;
			*.AppImage) dest="CipherGhost-${VERSION}-x86_64.AppImage" ;;
			*.pkg.tar.zst) dest="cipherghost-${VERSION}-1-x86_64.pkg.tar.zst" ;;
		esac
		cp -f "$f" "$OUT/$dest"
		echo "  $dest"
	done
chmod +x "$OUT"/*.AppImage 2>/dev/null || true

if [ "${CIPHERGHOST_SKIP_FINAL:-0}" != 1 ]; then
	bash scripts/build-arch-pkg.sh || echo "warning: Arch package not built"
	finalize
fi
