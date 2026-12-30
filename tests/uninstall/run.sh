#!/bin/bash
# Runs inside a disposable container (see scripts/test-uninstall.sh).
# Installs the application from the given artifact, removes it with the
# uninstaller, and verifies that every created file and directory is gone.
set -euo pipefail

case_name=${1:?usage: run.sh deb|rpm|arch|appimage}

die() {
	echo "FAIL: $*" >&2
	exit 1
}

snapshot() {
	find / -xdev \
		\( -path /proc -o -path /sys -o -path /dev -o -path /run -o -path /tmp \
			-o -path /var/log -o -path /var/cache \
			-o -path /var/lib/dpkg -o -path /var/lib/apt \
			-o -path /var/lib/rpm -o -path /var/lib/pacman \
			-o -path /var/lib/dnf -o -path /var/lib/yum \
			-o -path /var/lib/selinux -o -path /var/run \
			-o -path /repo -o -path /artifacts \
			-o -path /etc/ld.so.cache -o -path /etc/machine-id \
			-o -path /var/lib/systemd \) -prune -o -print 2>/dev/null |
		LC_ALL=C sort
}

snap_before() {
	snapshot > /tmp/snap-before
}

check_clean() {
	local label=$1
	snapshot > /tmp/snap-after
	if ! comm -3 /tmp/snap-before /tmp/snap-after > /tmp/snap.diff; then
		die "$label: cannot compare filesystem snapshots"
	fi
	if [ -s /tmp/snap.diff ]; then
		echo "Files left behind after $label (left: removed, right: added):" >&2
		cat /tmp/snap.diff >&2
		die "$label left files behind"
	fi
	echo "$label: filesystem clean"
}

assert_present() {
	local p
	for p in "$@"; do
		if [ ! -e "$p" ] && [ ! -L "$p" ]; then
			die "expected $p to exist"
		fi
	done
}

assert_absent() {
	local p
	for p in "$@"; do
		if [ -e "$p" ] || [ -L "$p" ]; then
			ls -ld "$p" >&2 || true
			die "$p was left behind"
		fi
	done
}

make_runtime_state() {
	mkdir -p /run/cipherghost /var/log/cyberghost/tester
	touch /run/cipherghost/tunnel /run/cipherghost/killswitch
	echo "openvpn log" > /var/log/cyberghost/tester/1700000000.log
}

package_paths=(
	/usr/lib/cipherghost
	/usr/libexec/cipherghost
	/usr/share/polkit-1/actions/io.github.fradinni.cipherghost.policy
	/usr/share/applications/cipherghost.desktop
	/usr/share/icons/hicolor/scalable/apps/cipherghost.svg
	/usr/share/metainfo/io.github.fradinni.cipherghost.metainfo.xml
	/usr/local/cyberghost
	/usr/bin/cyberghostvpn
	/var/lib/cipherghost
	/var/log/cyberghost
	/run/cipherghost
)

assert_installed() {
	assert_present \
		/usr/lib/cipherghost/system/system-setup.sh \
		/usr/libexec/cipherghost/cipherghost-helper \
		/usr/share/polkit-1/actions/io.github.fradinni.cipherghost.policy \
		/usr/local/cyberghost/cyberghostvpn \
		/usr/local/cyberghost/.installed-by-cipherghost \
		/usr/bin/cyberghostvpn \
		/usr/share/applications/cipherghost.desktop \
		/usr/share/icons/hicolor/scalable/apps/cipherghost.svg
}

make_old_cli_fixture() {
	mkdir -p /usr/local/cyberghost/openvpn
	chmod 700 /usr/local/cyberghost/openvpn
	printf '#!/bin/sh\nexit 0\n' > /usr/local/cyberghost/cyberghostvpn
	chmod 755 /usr/local/cyberghost/cyberghostvpn
	printf '9.9.9\n' > /usr/local/cyberghost/version
	chmod 644 /usr/local/cyberghost/version
	ln -sfn /usr/local/cyberghost/cyberghostvpn /usr/bin/cyberghostvpn
}

test_deb() {
	local pkg
	pkg=$(find /artifacts -maxdepth 1 -name 'cipherghost_*_amd64.deb' | head -n1)
	[ -n "$pkg" ] || die "no .deb in /artifacts"
	export DEBIAN_FRONTEND=noninteractive

	# 1. Plain package manager removal (prerm/postrm scripts).
	snap_before
	dpkg -i --force-depends "$pkg" >/tmp/install.log 2>&1 || {
		cat /tmp/install.log >&2
		die "dpkg install failed"
	}
	assert_installed
	make_runtime_state
	dpkg -r cipherghost >/tmp/remove.log 2>&1 || {
		cat /tmp/remove.log >&2
		die "dpkg remove failed"
	}
	assert_absent "${package_paths[@]}"
	check_clean "deb package removal"

	# 2. The shared uninstaller (used by the GUI uninstall button).
	snap_before
	dpkg -i --force-depends "$pkg" >/tmp/install.log 2>&1 || {
		cat /tmp/install.log >&2
		die "dpkg install failed"
	}
	assert_installed
	make_runtime_state
	/usr/lib/cipherghost/system/system-setup.sh uninstall >/tmp/uninstall.log 2>&1 || {
		cat /tmp/uninstall.log >&2
		die "system-setup.sh uninstall failed"
	}
	assert_absent "${package_paths[@]}"
	check_clean "deb system-setup.sh uninstall"

	# 3. An existing official CLI installation is kept.
	make_old_cli_fixture
	snap_before
	dpkg -i --force-depends "$pkg" >/tmp/install.log 2>&1 || {
		cat /tmp/install.log >&2
		die "dpkg install failed"
	}
	assert_present /usr/lib/cipherghost/system/system-setup.sh
	/usr/lib/cipherghost/system/system-setup.sh uninstall >/tmp/uninstall.log 2>&1 || {
		cat /tmp/uninstall.log >&2
		die "system-setup.sh uninstall failed"
	}
	assert_present /usr/local/cyberghost/cyberghostvpn /usr/local/cyberghost/version /usr/bin/cyberghostvpn
	assert_absent /usr/lib/cipherghost /usr/libexec/cipherghost /usr/share/polkit-1/actions/io.github.fradinni.cipherghost.policy
	check_clean "deb uninstall keeping the official CLI"
	rm -rf /usr/local/cyberghost /usr/bin/cyberghostvpn

	# 3b. Leftovers of an earlier AppImage installation are cleaned by a
	# plain package removal too (the manifest has package-owned paths too).
	snap_before
	mkdir -p /opt/cipherghost /var/lib/cipherghost
	printf 'appimage\n' > /opt/cipherghost/CipherGhost.AppImage
	chmod 755 /opt/cipherghost/CipherGhost.AppImage
	cat > /var/lib/cipherghost/installed-files <<'EOF'
/opt/cipherghost/CipherGhost.AppImage
/opt/cipherghost
/usr/libexec/cipherghost
/usr/libexec/cipherghost/cipherghost-helper
/usr/libexec/cipherghost/system-setup.sh
/usr/share/polkit-1/actions/io.github.fradinni.cipherghost.policy
/usr/share/applications/cipherghost.desktop
EOF
	chmod 644 /var/lib/cipherghost/installed-files
	dpkg -i --force-depends "$pkg" >/tmp/install.log 2>&1 || {
		cat /tmp/install.log >&2
		die "dpkg install failed"
	}
	dpkg -r cipherghost >/tmp/remove.log 2>&1 || {
		cat /tmp/remove.log >&2
		die "dpkg remove failed"
	}
	assert_absent /opt/cipherghost /var/lib/cipherghost /usr/libexec/cipherghost
	check_clean "deb package removal cleaning old AppImage leftovers"
}

test_rpm() {
	local pkg
	pkg=$(find /artifacts -maxdepth 1 -name 'cipherghost-*.x86_64.rpm' | head -n1)
	[ -n "$pkg" ] || die "no .rpm in /artifacts"
	# Shared directories provided by the dependencies on a real system; rpm
	# does not own directories, so create them in the minimal container.
	mkdir -p /usr/share/polkit-1/actions \
		/usr/share/icons/hicolor/{32x32,64x64,128x128,256x256,512x512,scalable}/apps

	# 1. Plain package manager removal (preun/postun scripts).
	snap_before
	rpm -ivh --nodeps --nosignature "$pkg" >/tmp/install.log 2>&1 || {
		cat /tmp/install.log >&2
		die "rpm install failed"
	}
	assert_installed
	make_runtime_state
	rpm -e --nodeps cipherghost >/tmp/remove.log 2>&1 || {
		cat /tmp/remove.log >&2
		die "rpm remove failed"
	}
	assert_absent "${package_paths[@]}"
	check_clean "rpm package removal"

	# 2. The shared uninstaller delegates to dnf.
	snap_before
	rpm -ivh --nodeps --nosignature "$pkg" >/tmp/install.log 2>&1 || {
		cat /tmp/install.log >&2
		die "rpm install failed"
	}
	assert_installed
	make_runtime_state
	/usr/lib/cipherghost/system/system-setup.sh uninstall >/tmp/uninstall.log 2>&1 || {
		cat /tmp/uninstall.log >&2
		die "system-setup.sh uninstall failed"
	}
	assert_absent "${package_paths[@]}"
	check_clean "rpm system-setup.sh uninstall"
}

test_arch() {
	local pkg
	pkg=$(find /artifacts -maxdepth 1 -name 'cipherghost-*-x86_64.pkg.tar.zst' | head -n1)
	[ -n "$pkg" ] || die "no Arch package in /artifacts"

	# 1. Plain package manager removal (pre_remove/post_remove hooks).
	snap_before
	pacman -U --noconfirm -dd "$pkg" >/tmp/install.log 2>&1 || {
		cat /tmp/install.log >&2
		die "pacman install failed"
	}
	assert_installed
	make_runtime_state
	pacman -R --noconfirm cipherghost >/tmp/remove.log 2>&1 || {
		cat /tmp/remove.log >&2
		die "pacman remove failed"
	}
	assert_absent "${package_paths[@]}"
	check_clean "pacman package removal"

	# 2. The shared uninstaller delegates to pacman.
	snap_before
	pacman -U --noconfirm -dd "$pkg" >/tmp/install.log 2>&1 || {
		cat /tmp/install.log >&2
		die "pacman install failed"
	}
	assert_installed
	make_runtime_state
	/usr/lib/cipherghost/system/system-setup.sh uninstall >/tmp/uninstall.log 2>&1 || {
		cat /tmp/uninstall.log >&2
		die "system-setup.sh uninstall failed"
	}
	assert_absent "${package_paths[@]}"
	check_clean "pacman system-setup.sh uninstall"
}

make_integration_fixture() {
	mkdir -p /opt/cipherghost /usr/local/bin
	printf 'appimage\n' > /opt/cipherghost/CipherGhost.AppImage
	chmod 755 /opt/cipherghost/CipherGhost.AppImage
	cat > /usr/share/applications/cipherghost.desktop <<'EOF'
[Desktop Entry]
Type=Application
Name=CipherGhost
Exec=/opt/cipherghost/CipherGhost.AppImage
EOF
	mkdir -p /usr/share/icons/hicolor/128x128/apps
	printf 'icon\n' > /usr/share/icons/hicolor/128x128/apps/cipherghost.png
	printf 'icon\n' > /usr/share/icons/hicolor/scalable/apps/cipherghost.svg
	ln -sfn /opt/cipherghost/CipherGhost.AppImage /usr/local/bin/cipherghost
}

test_appimage() {
	local appimage payload
	appimage=$(find /artifacts -maxdepth 1 -name 'CipherGhost-*.AppImage' | head -n1)
	[ -n "$appimage" ] || die "no AppImage in /artifacts"

	cd /tmp
	"$appimage" --appimage-extract >/tmp/extract.log 2>&1 || {
		cat /tmp/extract.log >&2
		die "cannot extract AppImage"
	}
	payload=/tmp/payload
	mkdir -p "$payload"
	tar -xf /tmp/squashfs-root/usr/share/cipherghost/payload.tar -C "$payload" ||
		die "no payload archive in the AppImage"
	rm -rf /tmp/squashfs-root

	# 1. AppImage setup with /opt integration, then the shared uninstaller.
	# Desktop directories exist on a real desktop; pre-create them so the
	# before/after comparison does not blame the uninstaller for them.
	mkdir -p /opt /usr/local/bin /usr/share/applications \
		/usr/share/icons/hicolor/128x128/apps /usr/share/icons/hicolor/scalable/apps \
		/usr/share/polkit-1/actions
	snap_before
	make_integration_fixture
	"$payload/system/system-setup.sh" install-cli "$payload" >/tmp/install.log 2>&1 || {
		cat /tmp/install.log >&2
		die "install-cli failed"
	}
	"$payload/system/system-setup.sh" install-helper "$payload" >/tmp/install.log 2>&1 || {
		cat /tmp/install.log >&2
		die "install-helper failed"
	}
	assert_present \
		/usr/libexec/cipherghost/cipherghost-helper \
		/usr/libexec/cipherghost/system-setup.sh \
		/usr/share/polkit-1/actions/io.github.fradinni.cipherghost.policy \
		/usr/local/cyberghost/cyberghostvpn \
		/usr/bin/cyberghostvpn \
		/var/lib/cipherghost/installed-files \
		/opt/cipherghost/CipherGhost.AppImage \
		/usr/share/applications/cipherghost.desktop \
		/usr/local/bin/cipherghost
	grep -qxF /usr/libexec/cipherghost/cipherghost-helper /var/lib/cipherghost/installed-files ||
		die "helper missing from the uninstall manifest"
	grep -qxF /opt/cipherghost/CipherGhost.AppImage /var/lib/cipherghost/installed-files ||
		die "AppImage integration missing from the uninstall manifest"
	make_runtime_state
	"$payload/system/system-setup.sh" uninstall >/tmp/uninstall.log 2>&1 || {
		cat /tmp/uninstall.log >&2
		die "AppImage system-setup.sh uninstall failed"
	}
	assert_absent \
		/usr/libexec/cipherghost \
		/usr/share/polkit-1/actions/io.github.fradinni.cipherghost.policy \
		/usr/local/cyberghost \
		/usr/bin/cyberghostvpn \
		/var/lib/cipherghost \
		/opt/cipherghost \
		/usr/share/applications/cipherghost.desktop \
		/usr/share/icons/hicolor/128x128/apps/cipherghost.png \
		/usr/share/icons/hicolor/scalable/apps/cipherghost.svg \
		/usr/local/bin/cipherghost \
		/var/log/cyberghost \
		/run/cipherghost
	check_clean "AppImage uninstall"

	# 1b. The universal installer's --uninstall uses the same cleanup.
	snap_before
	make_integration_fixture
	"$payload/system/system-setup.sh" install-cli "$payload" >/tmp/install.log 2>&1 || {
		cat /tmp/install.log >&2
		die "install-cli failed"
	}
	"$payload/system/system-setup.sh" install-helper "$payload" >/tmp/install.log 2>&1 || {
		cat /tmp/install.log >&2
		die "install-helper failed"
	}
	make_runtime_state
	/repo/packaging/installer/install.sh --uninstall >/tmp/uninstall.log 2>&1 || {
		cat /tmp/uninstall.log >&2
		die "install.sh --uninstall failed"
	}
	assert_absent \
		/usr/libexec/cipherghost \
		/usr/share/polkit-1/actions/io.github.fradinni.cipherghost.policy \
		/usr/local/cyberghost \
		/usr/bin/cyberghostvpn \
		/var/lib/cipherghost \
		/opt/cipherghost \
		/usr/share/applications/cipherghost.desktop \
		/usr/share/icons/hicolor/128x128/apps/cipherghost.png \
		/usr/share/icons/hicolor/scalable/apps/cipherghost.svg \
		/usr/local/bin/cipherghost \
		/var/log/cyberghost \
		/run/cipherghost
	check_clean "install.sh --uninstall"

	# 2. Legacy AppImage installation without a manifest.
	rm -rf /var/lib/cipherghost
	mkdir -p /usr/libexec/cipherghost /usr/share/polkit-1/actions
	printf '#!/bin/sh\nexit 0\n' > /usr/libexec/cipherghost/cipherghost-helper
	printf '#!/bin/sh\nexit 0\n' > /usr/libexec/cipherghost/system-setup.sh
	chmod 755 /usr/libexec/cipherghost/cipherghost-helper /usr/libexec/cipherghost/system-setup.sh
	printf '<policy/>\n' > /usr/share/polkit-1/actions/io.github.fradinni.cipherghost.policy
	date +%s > /usr/libexec/cipherghost/.installed-by-appimage
	mkdir -p /usr/local/cyberghost/openvpn
	printf '#!/bin/sh\nexit 0\n' > /usr/local/cyberghost/cyberghostvpn
	chmod 755 /usr/local/cyberghost/cyberghostvpn
	printf '1.6.0\n' > /usr/local/cyberghost/.installed-by-cipherghost
	ln -sfn /usr/local/cyberghost/cyberghostvpn /usr/bin/cyberghostvpn
	make_runtime_state
	"$payload/system/system-setup.sh" uninstall-all >/tmp/uninstall.log 2>&1 || {
		cat /tmp/uninstall.log >&2
		die "legacy uninstall-all failed"
	}
	assert_absent \
		/usr/libexec/cipherghost \
		/usr/share/polkit-1/actions/io.github.fradinni.cipherghost.policy \
		/usr/local/cyberghost \
		/usr/bin/cyberghostvpn \
		/var/log/cyberghost \
		/run/cipherghost

	# 3. An existing official CLI installation is kept.
	make_old_cli_fixture
	snap_before
	"$payload/system/system-setup.sh" install-cli "$payload" >/tmp/install.log 2>&1 || {
		cat /tmp/install.log >&2
		die "install-cli failed"
	}
	"$payload/system/system-setup.sh" install-helper "$payload" >/tmp/install.log 2>&1 || {
		cat /tmp/install.log >&2
		die "install-helper failed"
	}
	assert_absent /usr/local/cyberghost/.installed-by-cipherghost
	"$payload/system/system-setup.sh" uninstall >/tmp/uninstall.log 2>&1 || {
		cat /tmp/uninstall.log >&2
		die "system-setup.sh uninstall failed"
	}
	assert_present /usr/local/cyberghost/cyberghostvpn /usr/local/cyberghost/version /usr/bin/cyberghostvpn
	assert_absent /usr/libexec/cipherghost /usr/share/polkit-1/actions/io.github.fradinni.cipherghost.policy /var/lib/cipherghost
	check_clean "AppImage uninstall keeping the official CLI"
	rm -rf /usr/local/cyberghost /usr/bin/cyberghostvpn
}

case "$case_name" in
	deb) test_deb ;;
	rpm) test_rpm ;;
	arch) test_arch ;;
	appimage) test_appimage ;;
	*) die "unknown test case: $case_name" ;;
esac
echo "PASS: $case_name"
