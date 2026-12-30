#!/bin/bash
# Tests the uninstaller in disposable containers: installs the built package
# or AppImage, removes it, and checks that no files or directories are left.
#
# The host filesystem is never modified: the repository and release/ are
# mounted read-only and everything else happens inside the containers.
#
# Usage:
#   scripts/test-uninstall.sh                 all cases (deb, rpm, arch, appimage)
#   scripts/test-uninstall.sh deb appimage    only the named cases
#
# The artifacts are taken from release/ (build them first with
# scripts/build.sh). CONTAINER_ENGINE=podman|docker overrides the engine.
set -euo pipefail
cd "$(dirname "$0")/.."
ROOT=$PWD
ENGINE=${CONTAINER_ENGINE:-$(command -v podman || command -v docker || true)}
[ -n "$ENGINE" ] || { echo "error: podman or docker is required" >&2; exit 1; }

[ -f tests/uninstall/run.sh ] || { echo "error: tests/uninstall/run.sh is missing" >&2; exit 1; }
for f in release/cipherghost_*_amd64.deb release/cipherghost-*.x86_64.rpm \
	release/cipherghost-*-x86_64.pkg.tar.zst release/CipherGhost-*.AppImage; do
	[ -e "$f" ] || { echo "error: missing $f (run scripts/build.sh first)" >&2; exit 1; }
done

if [ $# -gt 0 ]; then
	CASES=("$@")
else
	CASES=(deb rpm arch appimage)
fi

image_for() {
	case "$1" in
		deb|appimage) echo "docker.io/library/ubuntu:22.04" ;;
		rpm) echo "docker.io/library/fedora:latest" ;;
		arch) echo "docker.io/library/archlinux:latest" ;;
		*) echo "error: unknown case '$1'" >&2; exit 2 ;;
	esac
}

failed=()
for c in "${CASES[@]}"; do
	image=$(image_for "$c")
	echo "==> Uninstall test: $c ($image)"
	if "$ENGINE" run --rm \
		-v "$ROOT":/repo:ro,z \
		-v "$ROOT/release":/artifacts:ro,z \
		"$image" bash /repo/tests/uninstall/run.sh "$c"; then
		echo "==> $c: OK"
	else
		echo "==> $c: FAILED" >&2
		failed+=("$c")
	fi
done

if [ "${#failed[@]}" -gt 0 ]; then
	echo "Failed uninstall tests: ${failed[*]}" >&2
	exit 1
fi
echo "All uninstall tests passed: ${CASES[*]}"
