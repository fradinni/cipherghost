#!/bin/bash
# Runs inside a disposable container (see scripts/test-uninstall.sh).
# Installs the application from /artifact, removes it with the uninstaller,
# and verifies that every created file and directory is gone.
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
			-o -path /var/lib/systemd \) -prune -o \
		-printf '%p %y %m %u:%g %l\n' 2>/dev/null | LC_ALL=C sort
}

snap_before() {
	snapshot > /tmp/snap-before
}

check_clean() {
	local label=$1 leftover
	snapshot > /tmp/snap-after
	if ! comm -3 /tmp/snap-before /tmp/snap-after > /tmp/snap.diff; then
		die "$label: cannot compare filesystem snapshots"
	fi
	if [ -s /tmp/snap.diff ]; then
		echo "Files left behind after $label (left: removed, right: added):" >&2
		cat /tmp/snap.diff >&2
		die "$label left files behind"
	fi
	for leftover in /run/cipherghost /run/cipherghost-setup.* /tmp/cipherghost-setup.*; do
		if [ -e "$leftover" ] || [ -L "$leftover" ]; then
			die "$label left $leftover behind"
		fi
	done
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

setup_fake_tools() {
	# Package maintainer scripts run with a minimal PATH (/usr/sbin:/usr/bin:...).
	cat > /usr/bin/nft <<'EOF'
#!/bin/sh
if [ "${1:-}" = "-f" ] && [ "${2:-}" = "-" ]; then
	while IFS= read -r line; do
		case "$line" in
			"delete table "*) printf '%s\n' "$line" >> /run/fake-nft.log ;;
		esac
	done
	exit 0
fi
printf '%s\n' "$*" >> /run/fake-nft.log
EOF
	chmod 755 /usr/bin/nft
}

assert_nft_clean() {
	[ -f /run/fake-nft.log ] || die "nft was never called"
	if grep -v -E '^delete table (inet cipherghost_(killswitch|v6guard)|ip6? wg-quick-cyberghost)$' \
		/run/fake-nft.log >/dev/null; then
		cat /run/fake-nft.log >&2
		die "nft touched a table other than the CipherGhost tables"
	fi
	grep -qx 'delete table inet cipherghost_killswitch' /run/fake-nft.log ||
		die "the kill switch table was not removed"
	grep -qx 'delete table inet cipherghost_v6guard' /run/fake-nft.log ||
		die "the IPv6 guard table was not removed"
}

assert_package_absent() {
	case "$case_name" in
		deb)
			if dpkg-query -W -f='${Status}' cipherghost 2>/dev/null | grep -q ' installed'; then
				die "the cipherghost package is still installed"
			fi
			;;
		rpm)
			if rpm -q cipherghost >/dev/null 2>&1; then
				die "the cipherghost package is still installed"
			fi
			;;
		arch)
			if pacman -Q cipherghost >/dev/null 2>&1; then
				die "the cipherghost package is still installed"
			fi
			;;
	esac
}

make_runtime_state() {
	mkdir -p /run/cipherghost /var/log/cyberghost/tester
	touch /run/cipherghost/tunnel /run/cipherghost/killswitch
	echo "openvpn log" > /var/log/cyberghost/tester/1700000000.log
	rm -f /run/fake-nft.log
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
	local p
	assert_present \
		/usr/lib/cipherghost/system/system-setup.sh \
		/usr/libexec/cipherghost/cipherghost-helper \
		/usr/share/polkit-1/actions/io.github.fradinni.cipherghost.policy \
		/usr/local/cyberghost/cyberghostvpn \
		/usr/local/cyberghost/.installed-by-cipherghost \
		/usr/bin/cyberghostvpn \
		/usr/share/applications/cipherghost.desktop \
		/usr/share/icons/hicolor/scalable/apps/cipherghost.svg
	for p in /usr/lib/cipherghost/system/system-setup.sh \
		/usr/libexec/cipherghost/cipherghost-helper \
		/usr/local/cyberghost/cyberghostvpn; do
		[ -x "$p" ] || die "$p is not executable"
	done
	[ "$(readlink /usr/bin/cyberghostvpn)" = /usr/local/cyberghost/cyberghostvpn ] ||
		die "/usr/bin/cyberghostvpn points to the wrong path"
}

make_old_cli_fixture() {
	mkdir -p /usr/local/cyberghost/openvpn
	chmod 700 /usr/local/cyberghost/openvpn
	printf '#!/bin/sh\nexit 0\n' > /usr/local/cyberghost/cyberghostvpn
	chmod 755 /usr/local/cyberghost/cyberghostvpn
	printf '9.9.9\n' > /usr/local/cyberghost/version
	chmod 644 /usr/local/cyberghost/version
	(umask 077 && printf 'private-key\n' > /usr/local/cyberghost/openvpn/client.key)
	ln -sfn /usr/local/cyberghost/cyberghostvpn /usr/bin/cyberghostvpn
}

assert_old_cli_kept() {
	assert_present /usr/local/cyberghost/cyberghostvpn /usr/local/cyberghost/version \
		/usr/local/cyberghost/openvpn/client.key /usr/bin/cyberghostvpn
	[ "$(cat /usr/local/cyberghost/openvpn/client.key)" = "private-key" ] ||
		die "the existing CLI key was modified"
}

parse_installed_deb() {
	[ -f /artifact ] || die "no .deb artifact mounted"
}

test_deb() {
	local pkg=/artifact
	parse_installed_deb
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
	assert_package_absent
	assert_absent "${package_paths[@]}"
	assert_nft_clean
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
	assert_package_absent
	assert_absent "${package_paths[@]}"
	assert_nft_clean
	check_clean "deb system-setup.sh uninstall"

	# 3. An existing official CLI installation is kept.
	make_old_cli_fixture
	snap_before
	dpkg -i --force-depends "$pkg" >/tmp/install.log 2>&1 || {
		cat /tmp/install.log >&2
		die "dpkg install failed"
	}
	assert_present /usr/lib/cipherghost/system/system-setup.sh
	make_runtime_state
	/usr/lib/cipherghost/system/system-setup.sh uninstall >/tmp/uninstall.log 2>&1 || {
		cat /tmp/uninstall.log >&2
		die "system-setup.sh uninstall failed"
	}
	assert_package_absent
	assert_old_cli_kept
	assert_present /var/log/cyberghost/tester/1700000000.log
	assert_absent /usr/lib/cipherghost /usr/libexec/cipherghost /usr/share/polkit-1/actions/io.github.fradinni.cipherghost.policy /run/cipherghost
	check_clean "deb uninstall keeping the official CLI"
	rm -rf /usr/local/cyberghost /usr/bin/cyberghostvpn /var/log/cyberghost

	# 4. Leftovers of an earlier manifest-based AppImage installation are
	# cleaned by a plain package removal too.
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
	assert_package_absent
	assert_absent /opt/cipherghost /var/lib/cipherghost /usr/libexec/cipherghost
	check_clean "deb package removal cleaning old AppImage leftovers"

	# 5. Pre-manifest AppImage files that the package does not own (/opt and
	# the /usr/local/bin symlink) are cleaned when a package took over.
	mkdir -p /usr/local/bin
	snap_before
	mkdir -p /opt/cipherghost
	printf 'appimage\n' > /opt/cipherghost/CipherGhost.AppImage
	chmod 755 /opt/cipherghost/CipherGhost.AppImage
	ln -sfn /opt/cipherghost/CipherGhost.AppImage /usr/local/bin/cipherghost
	dpkg -i --force-depends "$pkg" >/tmp/install.log 2>&1 || {
		cat /tmp/install.log >&2
		die "dpkg install failed"
	}
	dpkg -r cipherghost >/tmp/remove.log 2>&1 || {
		cat /tmp/remove.log >&2
		die "dpkg remove failed"
	}
	assert_package_absent
	assert_absent /opt/cipherghost /usr/local/bin/cipherghost
	check_clean "deb package removal cleaning pre-manifest leftovers"

	# 6. AppImage integration added while the package is installed is recorded
	# and removed by the shared uninstaller.
	snap_before
	dpkg -i --force-depends "$pkg" >/tmp/install.log 2>&1 || {
		cat /tmp/install.log >&2
		die "dpkg install failed"
	}
	make_integration_fixture
	/usr/lib/cipherghost/system/system-setup.sh install-helper /usr/lib/cipherghost >/tmp/install.log 2>&1 || {
		cat /tmp/install.log >&2
		die "install-helper over the package failed"
	}
	assert_present /var/lib/cipherghost/installed-files
	grep -qxF /opt/cipherghost/CipherGhost.AppImage /var/lib/cipherghost/installed-files ||
		die "the AppImage integration was not recorded over the package"
	/usr/lib/cipherghost/system/system-setup.sh uninstall >/tmp/uninstall.log 2>&1 || {
		cat /tmp/uninstall.log >&2
		die "system-setup.sh uninstall failed"
	}
	assert_package_absent
	assert_absent /opt/cipherghost /usr/local/bin/cipherghost \
		/usr/share/icons/hicolor/128x128/apps/cipherghost.png /var/lib/cipherghost
	check_clean "deb uninstall of AppImage integration over a package"
}

test_rpm() {
	local pkg=/artifact
	[ -f "$pkg" ] || die "no .rpm artifact mounted"
	# Shared directories provided by the dependencies on a real system; rpm
	# does not own directories, so create them in the minimal container.
	mkdir -p /usr/share/polkit-1/actions \
		/usr/share/icons/hicolor/{32x32,64x64,128x128,256x256,512x512,scalable}/apps

	# 1. Plain package manager removal (preun/postun scripts), with an upgrade
	# in between to check that upgrade hooks do not remove the CLI.
	snap_before
	rpm -ivh --nodeps --nosignature "$pkg" >/tmp/install.log 2>&1 || {
		cat /tmp/install.log >&2
		die "rpm install failed"
	}
	assert_installed
	make_runtime_state
	rpm -Uvh --replacepkgs --nodeps --nosignature "$pkg" >/tmp/upgrade.log 2>&1 || {
		cat /tmp/upgrade.log >&2
		die "rpm upgrade failed"
	}
	assert_present /usr/local/cyberghost/cyberghostvpn /var/log/cyberghost/tester/1700000000.log
	rpm -e --nodeps cipherghost >/tmp/remove.log 2>&1 || {
		cat /tmp/remove.log >&2
		die "rpm remove failed"
	}
	assert_package_absent
	assert_absent "${package_paths[@]}"
	assert_nft_clean
	check_clean "rpm package removal and upgrade"

	# 2. The shared uninstaller delegates to dnf without autoremoving dependencies.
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
	assert_package_absent
	assert_absent "${package_paths[@]}"
	assert_nft_clean
	check_clean "rpm system-setup.sh uninstall"
}

test_arch() {
	local pkg=/artifact
	[ -f "$pkg" ] || die "no Arch package artifact mounted"

	# 1. Plain package manager removal, reinstall first to exercise upgrade hooks.
	snap_before
	pacman -U --noconfirm -dd "$pkg" >/tmp/install.log 2>&1 || {
		cat /tmp/install.log >&2
		die "pacman install failed"
	}
	assert_installed
	pacman -U --noconfirm -dd "$pkg" >/tmp/upgrade.log 2>&1 || {
		cat /tmp/upgrade.log >&2
		die "pacman reinstall failed"
	}
	make_runtime_state
	pacman -R --noconfirm cipherghost >/tmp/remove.log 2>&1 || {
		cat /tmp/remove.log >&2
		die "pacman remove failed"
	}
	assert_package_absent
	assert_absent "${package_paths[@]}"
	assert_nft_clean
	check_clean "pacman package removal and reinstall"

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
	assert_package_absent
	assert_absent "${package_paths[@]}"
	assert_nft_clean
	check_clean "pacman system-setup.sh uninstall"
}

make_integration_fixture() {
	mkdir -p /opt/cipherghost /usr/local/bin /usr/share/applications \
		/usr/share/icons/hicolor/128x128/apps /usr/share/icons/hicolor/scalable/apps
	printf 'appimage\n' > /opt/cipherghost/CipherGhost.AppImage
	chmod 755 /opt/cipherghost/CipherGhost.AppImage
	cat > /usr/share/applications/cipherghost.desktop <<'EOF'
[Desktop Entry]
Type=Application
Name=CipherGhost
Exec=/opt/cipherghost/CipherGhost.AppImage
EOF
	printf 'icon\n' > /usr/share/icons/hicolor/128x128/apps/cipherghost.png
	printf 'icon\n' > /usr/share/icons/hicolor/scalable/apps/cipherghost.svg
	ln -sfn /opt/cipherghost/CipherGhost.AppImage /usr/local/bin/cipherghost
}

appimage_absent_paths=(
	/usr/libexec/cipherghost
	/usr/share/polkit-1/actions/io.github.fradinni.cipherghost.policy
	/usr/local/cyberghost
	/usr/bin/cyberghostvpn
	/var/lib/cipherghost
	/opt/cipherghost
	/usr/share/applications/cipherghost.desktop
	/usr/share/icons/hicolor/128x128/apps/cipherghost.png
	/usr/share/icons/hicolor/scalable/apps/cipherghost.svg
	/usr/local/bin/cipherghost
	/var/log/cyberghost
	/run/cipherghost
)

test_appimage() {
	local payload
	[ -f /artifact ] || die "no AppImage artifact mounted"

	cd /tmp
	/artifact --appimage-extract >/tmp/extract.log 2>&1 || {
		cat /tmp/extract.log >&2
		die "cannot extract AppImage"
	}
	payload=/tmp/payload
	mkdir -p "$payload"
	tar -xf /tmp/squashfs-root/usr/share/cipherghost/payload.tar -C "$payload" ||
		die "no payload archive in the AppImage"
	rm -rf /tmp/squashfs-root

	mkdir -p /opt /usr/local/bin /usr/share/applications \
		/usr/share/icons/hicolor/128x128/apps /usr/share/icons/hicolor/scalable/apps \
		/usr/share/polkit-1/actions

	# 1. AppImage setup with /opt integration, then the shared uninstaller.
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
	assert_absent "${appimage_absent_paths[@]}"
	assert_nft_clean
	check_clean "AppImage uninstall"
	# A second run is harmless.
	"$payload/system/system-setup.sh" uninstall >/tmp/uninstall2.log 2>&1 ||
		die "second AppImage uninstall failed"
	check_clean "second AppImage uninstall"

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
	assert_absent "${appimage_absent_paths[@]}"
	assert_nft_clean
	check_clean "install.sh --uninstall"

	# 1c. Malformed manifest lines and symlinks are ignored safely.
	printf 'sentinel\n' > /etc/cipherghost-sentinel
	chmod 644 /etc/cipherghost-sentinel
	snap_before
	mkdir -p /opt/cipherghost /var/lib/cipherghost
	ln -s /etc/cipherghost-sentinel /opt/cipherghost/CipherGhost.AppImage
	cat > /var/lib/cipherghost/installed-files <<'EOF'
relative/path
/opt/cipherghost/../../etc/cipherghost-sentinel
/etc/cipherghost-sentinel
/usr/libexec/cipherghost/../../../etc/cipherghost-sentinel
/opt/cipherghost/CipherGhost.AppImage
/opt/cipherghost
EOF
	chmod 644 /var/lib/cipherghost/installed-files
	"$payload/system/system-setup.sh" uninstall >/tmp/uninstall.log 2>&1 ||
		die "uninstall with a malformed manifest failed"
	assert_absent /opt/cipherghost /var/lib/cipherghost
	assert_present /etc/cipherghost-sentinel
	[ "$(cat /etc/cipherghost-sentinel)" = "sentinel" ] || die "the sentinel was modified"
	check_clean "malformed manifest cleanup"
	rm -f /etc/cipherghost-sentinel

	# 1d. A non-empty application directory is kept when a user file is inside.
	mkdir -p /opt/cipherghost /var/lib/cipherghost
	printf 'appimage\n' > /opt/cipherghost/CipherGhost.AppImage
	printf 'my file\n' > /opt/cipherghost/user.txt
	printf '/opt/cipherghost/CipherGhost.AppImage\n/opt/cipherghost\n' > /var/lib/cipherghost/installed-files
	"$payload/system/system-setup.sh" uninstall >/tmp/uninstall.log 2>&1 ||
		die "uninstall over a non-empty directory failed"
	assert_absent /opt/cipherghost/CipherGhost.AppImage /var/lib/cipherghost
	assert_present /opt/cipherghost/user.txt
	[ "$(cat /opt/cipherghost/user.txt)" = "my file" ] || die "the user file was modified"
	rm -rf /opt/cipherghost

	# 2. Legacy AppImage installation without a manifest, including the /opt
	# integration: the full uninstaller cleans all of it.
	snap_before
	make_integration_fixture
	mkdir -p /usr/libexec/cipherghost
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
	"$payload/system/system-setup.sh" uninstall >/tmp/uninstall.log 2>&1 || {
		cat /tmp/uninstall.log >&2
		die "legacy uninstall failed"
	}
	assert_absent "${appimage_absent_paths[@]}"
	assert_nft_clean
	check_clean "legacy AppImage uninstall"

	# 2b. New installer over an old installed system-setup.sh (no API marker).
	snap_before
	make_integration_fixture
	mkdir -p /usr/libexec/cipherghost
	cat > /usr/libexec/cipherghost/system-setup.sh <<'EOF'
#!/bin/bash
case "${1:-}" in
	uninstall-all)
		rm -f /usr/libexec/cipherghost/cipherghost-helper \
			/usr/libexec/cipherghost/system-setup.sh \
			/usr/libexec/cipherghost/.installed-by-appimage \
			/usr/share/polkit-1/actions/io.github.fradinni.cipherghost.policy
		rmdir /usr/libexec/cipherghost 2>/dev/null || true
		;;
	*) echo usage >&2; exit 2 ;;
esac
EOF
	chmod 755 /usr/libexec/cipherghost/system-setup.sh
	printf '#!/bin/sh\nexit 0\n' > /usr/libexec/cipherghost/cipherghost-helper
	chmod 755 /usr/libexec/cipherghost/cipherghost-helper
	printf '<policy/>\n' > /usr/share/polkit-1/actions/io.github.fradinni.cipherghost.policy
	date +%s > /usr/libexec/cipherghost/.installed-by-appimage
	mkdir -p /usr/local/cyberghost/openvpn
	printf '#!/bin/sh\nexit 0\n' > /usr/local/cyberghost/cyberghostvpn
	chmod 755 /usr/local/cyberghost/cyberghostvpn
	printf '1.6.0\n' > /usr/local/cyberghost/.installed-by-cipherghost
	ln -sfn /usr/local/cyberghost/cyberghostvpn /usr/bin/cyberghostvpn
	make_runtime_state
	/repo/packaging/installer/install.sh --uninstall >/tmp/uninstall.log 2>&1 || {
		cat /tmp/uninstall.log >&2
		die "install.sh --uninstall failed on an old installation"
	}
	assert_absent "${appimage_absent_paths[@]}"
	check_clean "install.sh --uninstall on an old installation"

	# 2c. Fallback cleanup when system-setup.sh is missing entirely.
	snap_before
	make_integration_fixture
	printf '<policy/>\n' > /usr/share/polkit-1/actions/io.github.fradinni.cipherghost.policy
	mkdir -p /usr/local/cyberghost/openvpn
	printf '#!/bin/sh\nexit 0\n' > /usr/local/cyberghost/cyberghostvpn
	chmod 755 /usr/local/cyberghost/cyberghostvpn
	printf '1.6.0\n' > /usr/local/cyberghost/.installed-by-cipherghost
	ln -sfn /usr/local/cyberghost/cyberghostvpn /usr/bin/cyberghostvpn
	make_runtime_state
	/repo/packaging/installer/install.sh --uninstall >/tmp/uninstall.log 2>&1 || {
		cat /tmp/uninstall.log >&2
		die "install.sh --uninstall fallback failed"
	}
	assert_absent "${appimage_absent_paths[@]}"
	check_clean "install.sh --uninstall fallback"

	# 3. An existing official CLI installation with its keys is kept.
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
	make_runtime_state
	"$payload/system/system-setup.sh" uninstall >/tmp/uninstall.log 2>&1 || {
		cat /tmp/uninstall.log >&2
		die "system-setup.sh uninstall failed"
	}
	assert_old_cli_kept
	assert_present /var/log/cyberghost/tester/1700000000.log
	assert_absent /usr/libexec/cipherghost /usr/share/polkit-1/actions/io.github.fradinni.cipherghost.policy /var/lib/cipherghost /run/cipherghost
	assert_nft_clean
	check_clean "AppImage uninstall keeping the official CLI"
	rm -rf /usr/local/cyberghost /usr/bin/cyberghostvpn /var/log/cyberghost

	# 4. A tunnel that cannot be stopped aborts the uninstall and keeps the
	# CLI, helper, policy and runtime state.
	mkdir -p /usr/libexec/cipherghost /usr/local/cyberghost/openvpn /run/cipherghost \
		/var/log/cyberghost/tester
	printf '#!/bin/sh\nexit 1\n' > /usr/libexec/cipherghost/cipherghost-helper
	chmod 755 /usr/libexec/cipherghost/cipherghost-helper
	printf '<policy/>\n' > /usr/share/polkit-1/actions/io.github.fradinni.cipherghost.policy
	printf '#!/bin/sh\nexit 0\n' > /usr/local/cyberghost/cyberghostvpn
	chmod 755 /usr/local/cyberghost/cyberghostvpn
	printf '1.6.0\n' > /usr/local/cyberghost/.installed-by-cipherghost
	touch /run/cipherghost/tunnel
	echo "log" > /var/log/cyberghost/tester/1700000000.log
	cp /bin/bash /tmp/openvpn
	/tmp/openvpn -c 'while :; do :; done' /usr/local/cyberghost/openvpn/fake &
	vpn_pid=$!
	sleep 0.2
	if "$payload/system/system-setup.sh" uninstall >/tmp/fail.log 2>&1; then
		kill "$vpn_pid" 2>/dev/null || true
		die "uninstall succeeded while a tunnel was still active"
	fi
	kill "$vpn_pid" 2>/dev/null || true
	wait "$vpn_pid" 2>/dev/null || true
	assert_present /usr/libexec/cipherghost/cipherghost-helper \
		/usr/share/polkit-1/actions/io.github.fradinni.cipherghost.policy \
		/usr/local/cyberghost/cyberghostvpn \
		/usr/local/cyberghost/.installed-by-cipherghost \
		/run/cipherghost/tunnel /var/log/cyberghost/tester/1700000000.log
	rm -rf /usr/libexec/cipherghost /usr/local/cyberghost /run/cipherghost /var/log/cyberghost /tmp/openvpn
	rm -f /usr/share/polkit-1/actions/io.github.fradinni.cipherghost.policy

	# 5. The real universal installer --appimage install/uninstall cycle.
	for tool in openvpn wg wg-quick openssl ip pkexec; do
		if ! command -v "$tool" >/dev/null 2>&1; then
			printf '#!/bin/sh\nexit 0\n' > "/usr/bin/$tool"
			chmod 755 "/usr/bin/$tool"
		fi
	done
	rm -rf /tmp/installer
	mkdir -p /tmp/installer
	cp /repo/packaging/installer/install.sh /tmp/installer/install.sh
	cp /artifact /tmp/installer/CipherGhost-1.0.0-x86_64.AppImage
	snap_before
	/tmp/installer/install.sh --appimage >/tmp/install.log 2>&1 || {
		cat /tmp/install.log >&2
		die "install.sh --appimage failed"
	}
	assert_present \
		/usr/libexec/cipherghost/cipherghost-helper \
		/usr/local/cyberghost/cyberghostvpn \
		/usr/bin/cyberghostvpn \
		/var/lib/cipherghost/installed-files \
		/opt/cipherghost/CipherGhost.AppImage \
		/usr/share/applications/cipherghost.desktop \
		/usr/local/bin/cipherghost
	grep -qxF /opt/cipherghost/CipherGhost.AppImage /var/lib/cipherghost/installed-files ||
		die "install.sh --appimage did not record its integration"
	make_runtime_state
	/tmp/installer/install.sh --uninstall >/tmp/uninstall.log 2>&1 || {
		cat /tmp/uninstall.log >&2
		die "install.sh --uninstall failed after --appimage"
	}
	assert_absent "${appimage_absent_paths[@]}"
	assert_nft_clean
	check_clean "install.sh --appimage install and uninstall"
	rm -rf /tmp/installer
}

setup_fake_tools

case "$case_name" in
	deb) test_deb ;;
	rpm) test_rpm ;;
	arch) test_arch ;;
	appimage) test_appimage ;;
	*) die "unknown test case: $case_name" ;;
esac
echo "PASS: $case_name"
