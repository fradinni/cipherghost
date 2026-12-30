//! Environment checks, one-time system setup, autostart and diagnostics.

use crate::helper::{self, HelperEvent, HelperOutcome};
use crate::models::Environment;
use crate::paths;
use crate::tunnel;
use std::cmp::Ordering;
use std::ffi::{CString, OsString};
use std::fs;
use std::io;
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::os::unix::fs::{DirBuilderExt, MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

/// Version of the helper shipped with this build (from helper/Cargo.toml).
const BUNDLED_HELPER_VERSION: &str = env!("CIPHERGHOST_HELPER_VERSION");

fn read_trim(path: impl AsRef<Path>) -> Option<String> {
    fs::read_to_string(path).ok().map(|s| s.trim().to_string()).filter(|s| !s.is_empty())
}

fn version_parts(v: &str) -> (Vec<u64>, Option<&str>) {
    let v = v.trim().trim_start_matches('v');
    let v = v.split('+').next().unwrap_or(v);
    let (core, pre) = match v.split_once('-') {
        Some((c, p)) => (c, Some(p)),
        None => (v, None),
    };
    let mut nums: Vec<u64> = core.split('.').map(|p| p.trim().parse().unwrap_or(0)).collect();
    while nums.last() == Some(&0) {
        nums.pop();
    }
    (nums, pre)
}

/// Compares versions such as "1.6", "1.6.0", "1.10.2" and "1.7.0-rc1"
/// (a pre-release ranks below its release).
pub fn version_cmp(a: &str, b: &str) -> Ordering {
    let (an, ap) = version_parts(a);
    let (bn, bp) = version_parts(b);
    an.cmp(&bn).then_with(|| match (ap, bp) {
        (None, None) => Ordering::Equal,
        (None, Some(_)) => Ordering::Greater,
        (Some(_), None) => Ordering::Less,
        (Some(x), Some(y)) => crate::cli::natural_key(x).cmp(&crate::cli::natural_key(y)),
    })
}

fn version_gt(a: &str, b: &str) -> bool {
    version_cmp(a, b) == Ordering::Greater
}

fn distro_name() -> String {
    static NAME: OnceLock<String> = OnceLock::new();
    NAME.get_or_init(|| {
        let text = fs::read_to_string("/etc/os-release").unwrap_or_default();
        text.lines()
            .find_map(|l| l.strip_prefix("PRETTY_NAME=").map(|v| v.trim_matches('"').to_string()))
            .unwrap_or_else(|| "Linux".into())
    })
    .clone()
}

/// Version reported by the installed helper (its `version` command needs no root).
fn helper_version() -> Option<String> {
    let out = std::process::Command::new(paths::HELPER_PATH).arg("version").output().ok()?;
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .find_map(|l| l.strip_prefix("@@VERSION ").map(|v| v.trim().to_string()))
}

pub fn pkexec_installed() -> bool {
    paths::system_binary(&["/usr/bin/pkexec", "/bin/pkexec"]).is_some()
}

/// Blocking: run it with `spawn_blocking`.
pub fn environment() -> Environment {
    let payload_available = paths::payload_dir().is_some() || paths::payload_archive().is_some();
    let bundled_cli_version = paths::bundled_cli_version();
    let cli_installed = paths::is_executable(Path::new(paths::CLI_PATH)) || paths::which("cyberghostvpn").is_some();
    let cli_version = read_trim(format!("{}/version", paths::CLI_DIR));
    let helper_installed = helper::helper_available();
    let policy_installed = Path::new(paths::POLICY_PATH).exists();

    // An AppImage update may ship a newer helper than the installed copy.
    let helper_outdated = helper_installed
        && paths::is_appimage()
        && helper_version().is_some_and(|v| version_gt(BUNDLED_HELPER_VERSION, &v));

    let cli_update_available = match (&bundled_cli_version, &cli_version) {
        (Some(b), Some(i)) => version_gt(b, i),
        _ => false,
    };

    let openvpn = paths::which("openvpn").is_some();
    let wireguard = paths::which("wg-quick").is_some() && paths::which("wg").is_some();
    let nft = paths::which("nft").is_some();
    let pkexec = pkexec_installed();
    let home_ok = Path::new(&format!("/home/{}", paths::user_name())).is_dir();

    let mut missing = Vec::new();
    if !cli_installed {
        missing.push("VPN engine (official CLI)".to_string());
    }
    if !helper_installed || !policy_installed {
        missing.push("Privileged helper".to_string());
    }
    if !openvpn {
        missing.push("OpenVPN".to_string());
    }
    if !wireguard {
        missing.push("WireGuard tools".to_string());
    }
    if !pkexec {
        missing.push("polkit (pkexec)".to_string());
    }
    let needs_setup = !cli_installed || !helper_installed || !policy_installed || !pkexec || (!openvpn && !wireguard) || helper_outdated;

    Environment {
        app_version: env!("CARGO_PKG_VERSION").to_string(),
        cli_installed,
        cli_version,
        bundled_cli_version,
        cli_update_available,
        helper_installed,
        helper_outdated,
        policy_installed,
        openvpn,
        wireguard,
        nft,
        pkexec,
        is_appimage: paths::is_appimage(),
        payload_available,
        home_ok,
        distro: distro_name(),
        needs_setup,
        missing,
    }
}

fn bash_path() -> Result<PathBuf, String> {
    paths::system_binary(&["/bin/bash", "/usr/bin/bash"]).ok_or_else(|| "bash is not installed.".to_string())
}

/// A private (0700, owned by the user) directory, removed when dropped.
struct Staging(PathBuf);

impl Drop for Staging {
    fn drop(&mut self) {
        if let Err(e) = fs::remove_dir_all(&self.0) {
            if e.kind() != io::ErrorKind::NotFound {
                eprintln!("cipherghost: cannot remove {}: {e}", self.0.display());
            }
        }
    }
}

/// A parent directory nobody else can rename entries in: private to the
/// user, or sticky (like /tmp).
fn safe_parent(dir: &Path) -> bool {
    let uid = unsafe { libc::getuid() };
    fs::metadata(dir).is_ok_and(|m| m.is_dir() && ((m.uid() == uid && m.mode() & 0o022 == 0) || m.mode() & 0o1000 != 0))
}

fn make_staging() -> Result<Staging, String> {
    let base = std::env::var_os("XDG_RUNTIME_DIR")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute() && safe_parent(p))
        .unwrap_or_else(std::env::temp_dir);
    if !safe_parent(&base) {
        return Err(format!("Cannot prepare the setup files: {} is not a safe temporary directory.", base.display()));
    }
    let template = base.join("cipherghost-setup-XXXXXX");
    let template = CString::new(template.as_os_str().as_bytes()).map_err(|e| e.to_string())?;
    let mut bytes = template.into_bytes_with_nul();
    let ptr = unsafe { libc::mkdtemp(bytes.as_mut_ptr().cast()) };
    if ptr.is_null() {
        return Err(format!("Cannot create a temporary directory: {}", io::Error::last_os_error()));
    }
    bytes.pop();
    let staging = Staging(PathBuf::from(OsString::from_vec(bytes)));
    let meta = fs::symlink_metadata(&staging.0).map_err(|e| format!("Cannot prepare the setup files: {e}"))?;
    if !meta.file_type().is_dir() || meta.uid() != unsafe { libc::getuid() } || meta.mode() & 0o077 != 0 {
        return Err("Cannot prepare the setup files: the temporary directory is not private.".into());
    }
    Ok(staging)
}

/// Copies regular files and directories; symbolic links are rejected so the
/// copy never reads outside the payload.
fn copy_dir(src: &Path, dst: &Path) -> io::Result<()> {
    for entry in fs::read_dir(src)? {
        let entry = entry?;
        let kind = entry.file_type()?;
        let from = entry.path();
        let to = dst.join(entry.file_name());
        if kind.is_symlink() {
            return Err(io::Error::other(format!("{} is a symbolic link", from.display())));
        } else if kind.is_dir() {
            fs::DirBuilder::new().mode(0o700).create(&to)?;
            copy_dir(&from, &to)?;
        } else if kind.is_file() {
            fs::copy(&from, &to)?;
            let mode = entry.metadata()?.permissions().mode() & 0o755;
            fs::set_permissions(&to, fs::Permissions::from_mode(mode | 0o400))?;
        }
    }
    Ok(())
}

/// Copies the bundled payload into a private temporary directory and returns
/// the path of its system-setup.sh.
///
/// The AppImage is a FUSE mount that root cannot read, so the payload is first
/// copied to a private temporary directory (root can read it despite 0700).
async fn stage_setup_script() -> Result<(Staging, PathBuf), String> {
    let staging = make_staging()?;
    if let Some(payload) = paths::payload_dir() {
        let dst = staging.0.clone();
        tokio::task::spawn_blocking(move || copy_dir(&payload, &dst))
            .await
            .map_err(|e| e.to_string())?
            .map_err(|e| format!("Cannot prepare the setup files: {e}"))?;
    } else if let Some(archive) = paths::payload_archive() {
        let status = tokio::process::Command::new("tar")
            .arg("-xf")
            .arg(&archive)
            .arg("-C")
            .arg(&staging.0)
            .kill_on_drop(true)
            .status()
            .await
            .map_err(|e| format!("Cannot extract the setup files: {e}"))?;
        if !status.success() {
            return Err("Cannot extract the setup files.".into());
        }
    } else {
        return Err("The installation files are missing from this build.".into());
    }
    let script = staging.0.join("system/system-setup.sh");
    if !fs::symlink_metadata(&script).is_ok_and(|m| m.file_type().is_file()) {
        return Err("The setup script is missing from the installation files.".into());
    }
    Ok((staging, script))
}

/// Root-only shell wrapper that copies the user-owned setup payload into a
/// private root directory, verifies it has no links or special files, then
/// runs the root-owned copy. This keeps root from ever reading or executing a
/// script that the unprivileged user can still modify.
const SECURE_SETUP_WRAPPER: &str = r#"set -eu
umask 022
src=$1
cmd=$2
[ -d "$src" ] || { echo "setup payload directory not found" >&2; exit 1; }
odd=$(find "$src" \( \( ! -type f ! -type d \) -o \( -type f -links +1 \) \) -print -quit 2>/dev/null) || { echo "cannot read the setup payload" >&2; exit 1; }
[ -z "$odd" ] || { echo "the setup payload contains a link or special file: $odd" >&2; exit 1; }
dir=$(mktemp -d /run/cipherghost-setup.XXXXXX 2>/dev/null || mktemp -d /tmp/cipherghost-setup.XXXXXX) || { echo "cannot create a temporary directory" >&2; exit 1; }
trap 'rm -rf -- "$dir"' EXIT HUP INT TERM
chown root:root "$dir" || exit 1
chmod 700 "$dir" || exit 1
cp -a --no-preserve=ownership "$src/." "$dir/" || exit 1
chown -R root:root "$dir" || exit 1
chmod -R go-w "$dir" || exit 1
chmod 700 "$dir" || exit 1
odd=$(find "$dir" \( \( ! -type f ! -type d \) -o \( -type f -links +1 \) \) -print -quit 2>/dev/null) || exit 1
[ -z "$odd" ] || { echo "the setup payload changed while it was copied: $odd" >&2; exit 1; }
[ -f "$dir/system/system-setup.sh" ] || { echo "the setup script is missing from the setup payload" >&2; exit 1; }
/bin/bash "$dir/system/system-setup.sh" "$cmd" "$dir"
"#;

async fn run_payload_as_root(
    bash: &Path,
    payload_dir: &Path,
    command: &str,
    on_event: impl FnMut(HelperEvent) + Send,
) -> Result<HelperOutcome, String> {
    let args: Vec<String> = vec![
        "-c".into(),
        SECURE_SETUP_WRAPPER.into(),
        "cipherghost-setup".into(),
        payload_dir.to_string_lossy().into_owned(),
        command.into(),
    ];
    helper::run_privileged(&bash.to_string_lossy(), &args, None, helper::SETUP_TIMEOUT, on_event).await
}

/// Runs the bundled system-setup.sh as root.
pub async fn run_setup(on_event: impl FnMut(HelperEvent) + Send) -> Result<HelperOutcome, String> {
    let bash = bash_path()?;
    let (staging, _) = stage_setup_script().await?;
    // Distribution packages own the helper and the policy: only install the
    // dependencies and the CLI then. The AppImage installs everything.
    let packaged = !paths::is_appimage() && helper::helper_available() && Path::new(paths::POLICY_PATH).exists();
    let command = if packaged { "install-packaged" } else { "install-all" };
    let result = run_payload_as_root(&bash, &staging.0, command, on_event).await;
    drop(staging);
    result
}

fn trusted_root_path(path: &Path) -> bool {
    use std::path::Component;
    if !path.is_absolute() {
        return false;
    }
    let mut cur = PathBuf::from("/");
    match fs::symlink_metadata("/") {
        Ok(m) if m.uid() == 0 && m.mode() & 0o022 == 0 => {}
        _ => return false,
    }
    for component in path.components() {
        match component {
            Component::RootDir => continue,
            Component::Normal(part) => cur.push(part),
            _ => return false,
        }
        let meta = match fs::symlink_metadata(&cur) {
            Ok(m) => m,
            Err(_) => return false,
        };
        if meta.file_type().is_symlink() || meta.uid() != 0 || meta.mode() & 0o022 != 0 {
            return false;
        }
        if cur == path {
            return meta.file_type().is_file() && meta.mode() & 0o111 != 0;
        }
        if !meta.is_dir() {
            return false;
        }
    }
    false
}

fn script_has_api2(path: &Path) -> bool {
    fs::read_to_string(path).is_ok_and(|text| text.lines().any(|l| l == "# cipherghost-setup-api=2"))
}

/// True when the uninstaller has components CipherGhost installed to remove.
fn system_cleanup_needed() -> bool {
    let marker = Path::new(paths::CLI_DIR).join(".installed-by-cipherghost");
    [
        paths::HELPER_PATH,
        paths::POLICY_PATH,
        paths::LIB_SETUP_SCRIPT,
        "/usr/libexec/cipherghost/system-setup.sh",
        "/var/lib/cipherghost/installed-files",
        "/opt/cipherghost",
    ]
    .iter()
    .any(|p| fs::symlink_metadata(p).is_ok())
        || fs::symlink_metadata(&marker).is_ok_and(|m| m.file_type().is_file())
}

enum RootAction {
    Direct(PathBuf, &'static str),
    Payload(Staging, &'static str),
}

/// Chooses how to run the root uninstall: a root-owned installed script when
/// it supports the current uninstall command, otherwise a verified copy of
/// the bundled payload made by the fixed root wrapper. Never executes a
/// user-writable script directly.
async fn uninstall_action() -> Result<RootAction, String> {
    let mut old: Option<PathBuf> = None;
    for p in [paths::SETUP_SCRIPT, paths::LIB_SETUP_SCRIPT] {
        let path = PathBuf::from(p);
        if trusted_root_path(&path) {
            if script_has_api2(&path) {
                return Ok(RootAction::Direct(path, "uninstall"));
            }
            if old.is_none() {
                old = Some(path);
            }
        }
    }
    if let Ok((staging, script)) = stage_setup_script().await {
        if script_has_api2(&script) {
            return Ok(RootAction::Payload(staging, "uninstall"));
        }
    }
    if paths::is_appimage() {
        if let Some(path) = old {
            return Ok(RootAction::Direct(path, "uninstall-all"));
        }
    }
    Err("The uninstallation files are missing or not trusted. Update the application or remove it with your package manager.".into())
}

/// Removes the application: the distributed package through its package
/// manager, or the AppImage components, and optionally the user's settings,
/// login and the AppImage file itself.
pub async fn run_uninstall(
    on_event: impl FnMut(HelperEvent) + Send,
    remove_data: bool,
) -> Result<HelperOutcome, String> {
    let mut outcome = if system_cleanup_needed() {
        let bash = bash_path()?;
        let action = uninstall_action().await?;
        let result = match action {
            RootAction::Direct(script, command) => {
                let args = vec![script.to_string_lossy().into_owned(), command.to_string()];
                helper::run_privileged(&bash.to_string_lossy(), &args, None, helper::SETUP_TIMEOUT, on_event).await?
            }
            RootAction::Payload(staging, command) => {
                let result = run_payload_as_root(&bash, &staging.0, command, on_event).await?;
                drop(staging);
                result
            }
        };
        result
    } else {
        HelperOutcome { ok: true, log: vec!["No system components to remove.".into()], ..HelperOutcome::default() }
    };

    if outcome.ok {
        let mut errors = Vec::new();
        if let Err(e) = crate::uninstall::remove_autostart() {
            errors.push(e);
        }
        if remove_data {
            if let Err(e) = crate::uninstall::cleanup_user_data() {
                errors.push(e);
            }
        }
        if paths::is_appimage() {
            if let Err(e) = crate::uninstall::remove_appimage() {
                errors.push(e);
            }
        }
        if !errors.is_empty() {
            outcome.ok = false;
            outcome.message = Some(errors.join(" "));
        }
    }
    Ok(outcome)
}

/// Quotes one argument of a desktop file `Exec` key: the argument is put in
/// double quotes with `"`, `` ` ``, `$` and `\` escaped, backslashes are then
/// escaped again for the string value, and `%` is written as `%%`.
pub fn desktop_exec_arg(arg: &str) -> Result<String, String> {
    if arg.chars().any(char::is_control) {
        return Err("The application path contains control characters.".into());
    }
    let mut inner = String::new();
    for c in arg.chars() {
        match c {
            '"' | '`' | '$' | '\\' => {
                inner.push('\\');
                inner.push(c);
            }
            '%' => inner.push_str("%%"),
            _ => inner.push(c),
        }
    }
    Ok(format!("\"{}\"", inner.replace('\\', "\\\\")))
}

pub fn autostart_exists() -> bool {
    fs::symlink_metadata(paths::autostart_file()).is_ok()
}

/// Writes or removes ~/.config/autostart/cipherghost.desktop.
pub fn set_autostart(enabled: bool) -> Result<(), String> {
    let file = paths::autostart_file();
    if !enabled {
        return match fs::remove_file(&file) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => Err(format!("Cannot remove {}: {e}", file.display())),
            _ => Ok(()),
        };
    }
    let exec = std::env::var("APPIMAGE")
        .ok()
        .or_else(|| std::env::current_exe().ok().map(|p| p.to_string_lossy().to_string()))
        .ok_or("cannot determine the application path")?;
    let quoted = desktop_exec_arg(&exec)?;
    let content = format!(
        "[Desktop Entry]\nType=Application\nName=CipherGhost\nComment=Start CipherGhost at login\nExec={quoted} --autostart\nIcon=cipherghost\nTerminal=false\nX-GNOME-Autostart-enabled=true\nX-KDE-autostart-after=panel\n"
    );
    paths::write_private(&file, content.as_bytes()).map_err(|e| format!("Cannot write {}: {e}", file.display()))
}

fn tail(text: &str, lines: usize) -> String {
    let all: Vec<&str> = text.lines().collect();
    let start = all.len().saturating_sub(lines);
    all[start..].join("\n")
}

/// The log of the running OpenVPN of the CLI, else the newest one written by the CLI.
fn log_file() -> Option<PathBuf> {
    if let Some(log) = tunnel::cli_openvpn().and_then(|p| p.log).filter(|p| p.is_file()) {
        return Some(log);
    }
    let dir = PathBuf::from("/var/log/cyberghost").join(paths::user_name());
    fs::read_dir(&dir).ok().and_then(|rd| {
        rd.flatten()
            .filter(|e| e.file_name().to_string_lossy().ends_with(".log"))
            .max_by_key(|e| e.metadata().and_then(|m| m.modified()).ok())
            .map(|e| e.path())
    })
}

/// Blocking: the last 200 lines of the OpenVPN log.
pub fn openvpn_log() -> String {
    log_file()
        .and_then(|p| tunnel::read_tail(&p, tunnel::LOG_WINDOW))
        .map(|t| tail(&t, 200))
        .unwrap_or_default()
}

/// Server name in an OpenVPN log ("remote = 'paris-s466-i03.cg-dialup.net'").
fn parse_log_server(log: &str) -> Option<String> {
    log.lines().find_map(|l| {
        let idx = l.find("remote = '")?;
        let rest = &l[idx + 10..];
        let host = rest.split('\'').next()?;
        Some(host.split('.').next().unwrap_or(host).to_string()).filter(|h| !h.is_empty())
    })
}

pub fn openvpn_log_server() -> Option<String> {
    let path = log_file()?;
    tunnel::read_head(&path, tunnel::LOG_WINDOW)
        .and_then(|t| parse_log_server(&t))
        .or_else(|| parse_log_server(&tunnel::read_tail(&path, tunnel::LOG_WINDOW)?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compares_versions() {
        assert!(version_gt("1.6.1", "1.6.0"));
        assert!(version_gt("1.10.0", "1.9.9"));
        assert!(!version_gt("1.6.0", "1.6.0"));
        assert_eq!(version_cmp("1.1", "1.1.0"), Ordering::Equal);
        assert_eq!(version_cmp("1.1.0.0", "1.1"), Ordering::Equal);
        assert!(version_gt("1.1.0", "1.1.0-rc1"));
        assert!(version_gt("1.1.0-rc10", "1.1.0-rc9"));
        assert!(version_gt("1.1.0-rc1", "1.0.9"));
        assert!(!version_gt("1.1.0-rc1", "1.1.0"));
        assert!(version_gt("v2", "1.9"));
    }

    #[test]
    fn quotes_desktop_exec_arguments() {
        assert_eq!(desktop_exec_arg("/opt/Cipher Ghost.AppImage").unwrap(), "\"/opt/Cipher Ghost.AppImage\"");
        assert_eq!(desktop_exec_arg(r#"/a"b"#).unwrap(), r#""/a\\"b""#);
        assert_eq!(desktop_exec_arg(r"/a\b").unwrap(), r#""/a\\\\b""#);
        assert_eq!(desktop_exec_arg("/a$b`c").unwrap(), r#""/a\\$b\\`c""#);
        assert_eq!(desktop_exec_arg("/100%/x").unwrap(), "\"/100%%/x\"");
        assert!(desktop_exec_arg("/a\nb").is_err());
    }

    #[test]
    fn finds_log_server() {
        let log = "Options:\n  remote = 'paris-s466-i03.cg-dialup.net'\n";
        assert_eq!(parse_log_server(log).as_deref(), Some("paris-s466-i03"));
        assert_eq!(parse_log_server("nothing"), None);
    }

    #[test]
    fn staging_is_private_and_removed() {
        let staging = make_staging().unwrap();
        let path = staging.0.clone();
        let meta = fs::symlink_metadata(&path).unwrap();
        assert_eq!(meta.mode() & 0o777, 0o700);
        let src = path.join("src");
        fs::create_dir_all(src.join("system")).unwrap();
        fs::write(src.join("system/system-setup.sh"), "echo").unwrap();
        let dst = path.join("dst");
        fs::create_dir(&dst).unwrap();
        copy_dir(&src, &dst).unwrap();
        assert!(dst.join("system/system-setup.sh").is_file());
        std::os::unix::fs::symlink("/etc/hostname", src.join("link")).unwrap();
        fs::create_dir(path.join("dst2")).unwrap();
        assert!(copy_dir(&src, &path.join("dst2")).unwrap_err().to_string().contains("symbolic link"));
        drop(staging);
        assert!(!path.exists());
    }

    #[test]
    fn secure_setup_wrapper_is_valid_shell() {
        let dir = std::env::temp_dir().join(format!("cipherghost-wrapper-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let script = dir.join("wrapper.sh");
        fs::write(&script, SECURE_SETUP_WRAPPER).unwrap();
        let status = std::process::Command::new("/bin/bash")
            .arg("-n")
            .arg(&script)
            .status()
            .unwrap();
        assert!(status.success());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn recognizes_api2_and_refuses_user_owned_scripts() {
        let dir = std::env::temp_dir().join(format!("cipherghost-api-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let script = dir.join("system-setup.sh");
        fs::write(&script, "#!/bin/bash\n# cipherghost-setup-api=2\nexit 0\n").unwrap();
        assert!(script_has_api2(&script));
        assert!(!trusted_root_path(&script));
        fs::write(&script, "#!/bin/bash\nexit 0\n").unwrap();
        assert!(!script_has_api2(&script));
        let _ = fs::remove_dir_all(&dir);
    }
}
