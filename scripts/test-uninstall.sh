#!/bin/bash
# Tests the uninstaller in disposable containers: installs the built package
# or AppImage, removes it, and checks that no files or directories are left.
#
# The host filesystem is never modified or relabelled: the repository and the
# selected artifact are mounted read-only (SELinux confinement disabled for the
# container), there is no network inside, and everything else happens inside
# the disposable container.
#
# Usage:
#   scripts/test-uninstall.sh                 all cases (deb, rpm, arch, appimage)
#   scripts/test-uninstall.sh deb appimage    only the named cases
#
# The artifacts are taken from release/ (build them first with
# scripts/build.sh) and checked against SHA256SUMS. CONTAINER_ENGINE=podman|docker
# overrides the engine; TEST_UBUNTU_IMAGE, TEST_FEDORA_IMAGE and TEST_ARCH_IMAGE
# override the pinned images.
set -euo pipefail
cd "$(dirname "$0")/.."
ROOT=$PWD
ENGINE=${CONTAINER_ENGINE:-$(command -v podman || command -v docker || true)}
[ -n "$ENGINE" ] || { echo "error: podman or docker is required" >&2; exit 1; }
VERSION=$(node -p "require('./package.json').version")

[ -f tests/uninstall/run.sh ] || { echo "error: tests/uninstall/run.sh is missing" >&2; exit 1; }
(cd release && sha256sum --quiet -c SHA256SUMS) ||
	{ echo "error: release/SHA256SUMS does not match (rebuild first)" >&2; exit 1; }

if [ $# -gt 0 ]; then
	CASES=("$@")
else
	CASES=(deb rpm arch appimage)
fi

artifact_for() {
	case "$1" in
		deb) echo "release/cipherghost_${VERSION}_amd64.deb" ;;
		rpm) echo "release/cipherghost-${VERSION}-1.x86_64.rpm" ;;
		arch) echo "release/cipherghost-${VERSION}-1-x86_64.pkg.tar.zst" ;;
		appimage) echo "release/CipherGhost-${VERSION}-x86_64.AppImage" ;;
		*) echo "error: unknown case '$1'" >&2; exit 2 ;;
	esac
}

UBUNTU_IMAGE=${TEST_UBUNTU_IMAGE:-docker.io/library/ubuntu:22.04@sha256:98510ac07bb4545e389be502a8918b385c018bfe4ceeb5ac7e0375c782268b04}
FEDORA_IMAGE=${TEST_FEDORA_IMAGE:-docker.io/library/fedora:44@sha256:b189269dfee735c54ebcd3b4e43ff2dc0d4a4b07855468970217c9df57968eb0}
ARCH_IMAGE=${TEST_ARCH_IMAGE:-docker.io/library/archlinux:latest@sha256:bddb91b7a73f31ed6be307fc8ec75e5dd59ff8ccf6c5a1bbb8205f14702c6b4a}

image_for() {
	case "$1" in
		deb|appimage) echo "$UBUNTU_IMAGE" ;;
		rpm) echo "$FEDORA_IMAGE" ;;
		arch) echo "$ARCH_IMAGE" ;;
		*) echo "error: unknown case '$1'" >&2; exit 2 ;;
	esac
}

failed=()
for c in "${CASES[@]}"; do
	artifact=$(artifact_for "$c")
	image=$(image_for "$c")
	[ -f "$artifact" ] || { echo "error: missing $artifact (run scripts/build.sh first)" >&2; exit 1; }
	echo "==> Uninstall test: $c ($image)"
	if "$ENGINE" run --rm --platform linux/amd64 --network none \
		--security-opt label=disable \
		-v "$ROOT":/repo:ro \
		-v "$ROOT/$artifact":/artifact:ro \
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
