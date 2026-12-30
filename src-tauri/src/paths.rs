//! Well-known file locations shared by the GUI, the helper and the packages.

use std::ffi::CStr;
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::OnceLock;

pub const HELPER_PATH: &str = "/usr/libexec/cipherghost/cipherghost-helper";
pub const POLICY_PATH: &str = "/usr/share/polkit-1/actions/io.github.fradinni.cipherghost.policy";
pub const SETUP_SCRIPT: &str = "/usr/libexec/cipherghost/system-setup.sh";
pub const LIB_SETUP_SCRIPT: &str = "/usr/lib/cipherghost/system/system-setup.sh";
pub const CLI_DIR: &str = "/usr/local/cyberghost";
pub const CLI_PATH: &str = "/usr/local/cyberghost/cyberghostvpn";
pub const KS_MARKER: &str = "/run/cipherghost/killswitch";
pub const TUNNEL_FILE: &str = "/run/cipherghost/tunnel";
/// Name of the WireGuard interface created by the CLI.
pub const WG_IFACE: &str = "cyberghost";
pub const APP_DIR_NAME: &str = "cipherghost";

fn lookup_user_name() -> Option<String> {
    let uid = unsafe { libc::getuid() };
    let mut pw: libc::passwd = unsafe { std::mem::zeroed() };
    let mut result: *mut libc::passwd = std::ptr::null_mut();
    let mut buf = vec![0u8; 1024];
    loop {
        let rc = unsafe { libc::getpwuid_r(uid, &mut pw, buf.as_mut_ptr().cast(), buf.len(), &mut result) };
        if rc == libc::ERANGE && buf.len() < 1 << 20 {
            buf.resize(buf.len() * 4, 0);
            continue;
        }
        if rc != 0 || result.is_null() {
            return None;
        }
        let name = unsafe { CStr::from_ptr(pw.pw_name) };
        return Some(name.to_string_lossy().into_owned());
    }
}

pub fn user_name() -> String {
    static NAME: OnceLock<String> = OnceLock::new();
    NAME.get_or_init(|| lookup_user_name().unwrap_or_else(|| std::env::var("USER").unwrap_or_default()))
        .clone()
}

pub fn home_dir() -> PathBuf {
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(format!("/home/{}", user_name())))
}

/// The CLI always uses /home/<user>/.cyberghost.
pub fn cg_home() -> PathBuf {
    PathBuf::from(format!("/home/{}/.cyberghost", user_name()))
}

/// $XDG_CONFIG_HOME, else ~/.config.
pub fn config_base() -> PathBuf {
    std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .unwrap_or_else(|| home_dir().join(".config"))
}

pub fn config_dir() -> PathBuf {
    config_base().join(APP_DIR_NAME)
}

pub fn autostart_file() -> PathBuf {
    config_base().join("autostart").join(format!("{APP_DIR_NAME}.desktop"))
}

/// Replaces `path` atomically with `data`: a new 0600 file in the same
/// directory, flushed to disk, then renamed over the target.
pub fn write_private(path: &Path, data: &[u8]) -> io::Result<()> {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let dir = path.parent().ok_or_else(|| io::Error::other("invalid path"))?;
    fs::DirBuilder::new().recursive(true).mode(0o700).create(dir)?;
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let tmp = dir.join(format!(".{name}.{}-{}.tmp", std::process::id(), COUNTER.fetch_add(1, Ordering::Relaxed)));
    let result = (|| {
        let mut file = OpenOptions::new().write(true).create_new(true).mode(0o600).open(&tmp)?;
        file.write_all(data)?;
        file.sync_all()?;
        fs::rename(&tmp, path)?;
        if let Ok(d) = fs::File::open(dir) {
            let _ = d.sync_all();
        }
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    result
}

pub fn is_appimage() -> bool {
    std::env::var_os("APPIMAGE").is_some()
}

fn is_payload(dir: &Path) -> bool {
    dir.join("system/system-setup.sh").is_file()
}

/// Directory with the bundled CLI payload and system files
/// (`<prefix>/lib/cipherghost` next to `<prefix>/bin/<exe>`).
pub fn payload_dir() -> Option<PathBuf> {
    if cfg!(any(debug_assertions, test)) {
        if let Some(dir) = std::env::var_os("CIPHERGHOST_PAYLOAD_DIR").map(PathBuf::from) {
            if is_payload(&dir) {
                return Some(dir);
            }
        }
    }
    let exe = std::env::current_exe().ok()?;
    let prefix = exe.parent()?.parent()?;
    let mut candidates = vec![prefix.join("lib").join(APP_DIR_NAME)];
    if let Some(appdir) = std::env::var_os("APPDIR").map(PathBuf::from) {
        candidates.push(appdir.join("usr/lib").join(APP_DIR_NAME));
    }
    candidates.push(PathBuf::from("/usr/lib").join(APP_DIR_NAME));
    candidates.into_iter().find(|p| is_payload(p))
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

/// First executable among fixed system paths (never searched in $PATH).
pub fn system_binary(candidates: &[&str]) -> Option<PathBuf> {
    candidates.iter().map(PathBuf::from).find(|p| is_executable(p))
}

pub fn is_executable(p: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    std::fs::metadata(p).map(|m| m.is_file() && m.permissions().mode() & 0o111 != 0).unwrap_or(false)
}

/// Path of the CLI used for unprivileged listing commands.
pub fn cli_binary() -> Option<PathBuf> {
    let fixed = PathBuf::from(CLI_PATH);
    if is_executable(&fixed) {
        return Some(fixed);
    }
    which("cyberghostvpn")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    #[test]
    fn writes_private_files_atomically() {
        let dir = std::env::temp_dir().join(format!("cipherghost-paths-test-{}", std::process::id()));
        let file = dir.join("sub/data.json");
        write_private(&file, b"one").unwrap();
        write_private(&file, b"two").unwrap();
        assert_eq!(fs::read_to_string(&file).unwrap(), "two");
        assert_eq!(fs::metadata(&file).unwrap().permissions().mode() & 0o777, 0o600);
        assert_eq!(fs::read_dir(file.parent().unwrap()).unwrap().count(), 1);
        assert!(!user_name().is_empty());
        let _ = fs::remove_dir_all(&dir);
    }
}
