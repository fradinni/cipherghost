//! Well-known file locations shared by the GUI, the helper and the packages.

use std::ffi::CStr;
use std::path::{Path, PathBuf};

pub const HELPER_PATH: &str = "/usr/libexec/cyberghost-vpn-gui/cyberghost-vpn-helper";
pub const POLICY_PATH: &str = "/usr/share/polkit-1/actions/org.cgvpn.gui.policy";
pub const CLI_DIR: &str = "/usr/local/cyberghost";
pub const CLI_PATH: &str = "/usr/local/cyberghost/cyberghostvpn";
pub const KS_MARKER: &str = "/run/cyberghost-vpn-gui/killswitch";
pub const WG_IFACE: &str = "cyberghost";
pub const APP_DIR_NAME: &str = "cyberghost-vpn-gui";

pub fn user_name() -> String {
    let uid = unsafe { libc::getuid() };
    let pw = unsafe { libc::getpwuid(uid) };
    if !pw.is_null() {
        let name = unsafe { CStr::from_ptr((*pw).pw_name) };
        return name.to_string_lossy().into_owned();
    }
    std::env::var("USER").unwrap_or_default()
}

pub fn home_dir() -> PathBuf {
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(format!("/home/{}", user_name())))
}

/// The CyberGhost CLI always uses /home/<user>/.cyberghost.
pub fn cg_home() -> PathBuf {
    PathBuf::from(format!("/home/{}/.cyberghost", user_name()))
}

pub fn config_dir() -> PathBuf {
    let base = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .unwrap_or_else(|| home_dir().join(".config"));
    base.join(APP_DIR_NAME)
}

pub fn autostart_file() -> PathBuf {
    let base = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .unwrap_or_else(|| home_dir().join(".config"));
    base.join("autostart").join(format!("{APP_DIR_NAME}.desktop"))
}

pub fn is_appimage() -> bool {
    std::env::var_os("APPIMAGE").is_some()
}

/// Directory with the bundled CLI payload and system files
/// (`<prefix>/lib/cyberghost-vpn-gui` next to `<prefix>/bin/<exe>`).
pub fn payload_dir() -> Option<PathBuf> {
    if let Some(dir) = std::env::var_os("CGVPN_PAYLOAD_DIR").map(PathBuf::from) {
        if dir.is_dir() {
            return Some(dir);
        }
    }
    let exe = std::env::current_exe().ok()?;
    let prefix = exe.parent()?.parent()?;
    let mut candidates = vec![prefix.join("lib").join(APP_DIR_NAME)];
    if let Some(appdir) = std::env::var_os("APPDIR").map(PathBuf::from) {
        candidates.push(appdir.join("usr/lib").join(APP_DIR_NAME));
    }
    candidates.push(PathBuf::from("/usr/lib").join(APP_DIR_NAME));
    candidates.into_iter().find(|p| p.join("system").is_dir() || p.join("cli").is_dir())
}

/// The AppImage ships the payload as a tarball so that linuxdeploy does not
/// rewrite the bundled binaries (it adds RUNPATHs to every ELF file it finds).
pub fn payload_archive() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let prefix = exe.parent()?.parent()?;
    let mut candidates = vec![prefix.join("share").join(APP_DIR_NAME).join("payload.tar")];
    if let Some(appdir) = std::env::var_os("APPDIR").map(PathBuf::from) {
        candidates.push(appdir.join("usr/share").join(APP_DIR_NAME).join("payload.tar"));
    }
    candidates.into_iter().find(|p| p.is_file())
}

/// Version of the CLI shipped with this build.
pub fn bundled_cli_version() -> Option<String> {
    let from_dir = payload_dir().and_then(|d| std::fs::read_to_string(d.join("cli/version")).ok());
    let from_archive = || {
        let archive = payload_archive()?;
        std::fs::read_to_string(archive.with_file_name("cli-version")).ok()
    };
    from_dir.or_else(from_archive).map(|s| s.trim().to_string()).filter(|s| !s.is_empty())
}

pub fn which(name: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH").unwrap_or_default();
    let mut dirs: Vec<PathBuf> = std::env::split_paths(&path).collect();
    for extra in ["/usr/sbin", "/sbin", "/usr/local/sbin", "/usr/bin", "/bin"] {
        dirs.push(PathBuf::from(extra));
    }
    dirs.into_iter().map(|d| d.join(name)).find(|p| is_executable(p))
}

pub fn is_executable(p: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    std::fs::metadata(p).map(|m| m.is_file() && m.permissions().mode() & 0o111 != 0).unwrap_or(false)
}

/// Path of the CyberGhost CLI used for unprivileged listing commands.
pub fn cli_binary() -> Option<PathBuf> {
    let fixed = PathBuf::from(CLI_PATH);
    if is_executable(&fixed) {
        return Some(fixed);
    }
    which("cyberghostvpn")
}
