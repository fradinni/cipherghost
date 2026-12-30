//! Environment checks, one-time system setup, autostart and diagnostics.

use crate::helper::{self, HelperEvent, HelperOutcome};
use crate::models::Environment;
use crate::paths;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

fn read_trim(path: impl AsRef<Path>) -> Option<String> {
    fs::read_to_string(path).ok().map(|s| s.trim().to_string()).filter(|s| !s.is_empty())
}

fn version_gt(a: &str, b: &str) -> bool {
    let parse = |v: &str| -> Vec<u64> { v.split(['.', '-']).map(|p| p.parse().unwrap_or(0)).collect() };
    parse(a) > parse(b)
}

fn distro_name() -> String {
    let text = fs::read_to_string("/etc/os-release").unwrap_or_default();
    for line in text.lines() {
        if let Some(v) = line.strip_prefix("PRETTY_NAME=") {
            return v.trim_matches('"').to_string();
        }
    }
    "Linux".into()
}

/// Version reported by the installed helper (its `version` command needs no root).
fn helper_version() -> Option<String> {
    let out = std::process::Command::new(paths::HELPER_PATH).arg("version").output().ok()?;
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .find_map(|l| l.strip_prefix("@@VERSION ").map(|v| v.trim().to_string()))
}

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
        && helper_version().is_some_and(|v| version_gt(env!("CARGO_PKG_VERSION"), &v));

    let cli_update_available = match (&bundled_cli_version, &cli_version) {
        (Some(b), Some(i)) => version_gt(b, i),
        _ => false,
    };

    let openvpn = paths::which("openvpn").is_some();
    let wireguard = paths::which("wg-quick").is_some() && paths::which("wg").is_some();
    let nft = paths::which("nft").is_some();
    let pkexec = paths::which("pkexec").is_some();
    let home_ok = Path::new(&format!("/home/{}", paths::user_name())).is_dir();

    let mut missing = Vec::new();
    if !cli_installed {
        missing.push("CyberGhost CLI engine".to_string());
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

fn copy_dir(src: &Path, dst: &Path) -> std::io::Result<()> {
    fs::create_dir_all(dst)?;
    for entry in fs::read_dir(src)? {
        let entry = entry?;
        let from = entry.path();
        let to = dst.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            copy_dir(&from, &to)?;
        } else {
            fs::copy(&from, &to)?;
            let mode = fs::metadata(&from)?.permissions().mode();
            fs::set_permissions(&to, fs::Permissions::from_mode(mode | 0o444))?;
        }
    }
    fs::set_permissions(dst, fs::Permissions::from_mode(0o755))?;
    Ok(())
}

/// Runs the bundled system-setup.sh as root.
///
/// The AppImage is a FUSE mount that root cannot read, so the payload is first
/// copied to a temporary directory.
pub async fn run_setup(on_event: impl FnMut(HelperEvent) + Send) -> Result<HelperOutcome, String> {
    let bash = paths::which("bash").unwrap_or_else(|| PathBuf::from("/bin/bash"));
    let staging = std::env::temp_dir().join(format!("cyberghost-vpn-gui-setup-{}", std::process::id()));
    let _ = fs::remove_dir_all(&staging);
    if let Some(payload) = paths::payload_dir() {
        copy_dir(&payload, &staging).map_err(|e| format!("Cannot prepare the setup files: {e}"))?;
    } else if let Some(archive) = paths::payload_archive() {
        fs::create_dir_all(&staging).map_err(|e| e.to_string())?;
        let status = std::process::Command::new("tar")
            .arg("-xf")
            .arg(&archive)
            .arg("-C")
            .arg(&staging)
            .status()
            .map_err(|e| format!("Cannot extract the setup files: {e}"))?;
        if !status.success() {
            return Err("Cannot extract the setup files.".into());
        }
        let _ = fs::set_permissions(&staging, fs::Permissions::from_mode(0o755));
    } else {
        return Err("The installation files are missing from this build.".into());
    }

    let script = staging.join("system/system-setup.sh");
    // Distribution packages own the helper and the policy: only install the
    // dependencies and the CLI then. The AppImage installs everything.
    let packaged = !paths::is_appimage() && helper::helper_available() && Path::new(paths::POLICY_PATH).exists();
    let command = if packaged { "install-packaged" } else { "install-all" };
    let args: Vec<String> = vec![
        script.to_string_lossy().into(),
        command.into(),
        staging.to_string_lossy().into(),
    ];
    let result = helper::run_privileged(&bash.to_string_lossy(), &args, None, on_event).await;
    let _ = fs::remove_dir_all(&staging);
    result
}

/// Removes the components installed by the AppImage setup.
pub async fn run_uninstall(on_event: impl FnMut(HelperEvent) + Send) -> Result<HelperOutcome, String> {
    let script = Path::new("/usr/libexec/cyberghost-vpn-gui/system-setup.sh");
    if !script.exists() {
        return Err("Nothing to remove: the system components were installed by a package. Use your package manager.".into());
    }
    let bash = paths::which("bash").unwrap_or_else(|| PathBuf::from("/bin/bash"));
    let args = vec![script.to_string_lossy().to_string(), "uninstall-all".to_string()];
    helper::run_privileged(&bash.to_string_lossy(), &args, None, on_event).await
}

/// Writes or removes ~/.config/autostart/cyberghost-vpn-gui.desktop.
pub fn set_autostart(enabled: bool) -> Result<(), String> {
    let file = paths::autostart_file();
    if !enabled {
        let _ = fs::remove_file(&file);
        return Ok(());
    }
    let exec = std::env::var("APPIMAGE")
        .ok()
        .or_else(|| std::env::current_exe().ok().map(|p| p.to_string_lossy().to_string()))
        .ok_or("cannot determine the application path")?;
    let quoted = format!("\"{}\"", exec.replace('\\', "\\\\").replace('"', "\\\""));
    let content = format!(
        "[Desktop Entry]\nType=Application\nName=CyberGhost VPN\nComment=Start CyberGhost VPN at login\nExec={quoted} --autostart\nIcon=cyberghost-vpn-gui\nTerminal=false\nX-GNOME-Autostart-enabled=true\nX-KDE-autostart-after=panel\n"
    );
    if let Some(dir) = file.parent() {
        fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    fs::write(&file, content).map_err(|e| e.to_string())
}

fn tail(text: &str, lines: usize) -> String {
    let all: Vec<&str> = text.lines().collect();
    let start = all.len().saturating_sub(lines);
    all[start..].join("\n")
}

/// The last OpenVPN log written by the CLI (readable by the user).
pub fn openvpn_log() -> String {
    let dir = PathBuf::from("/var/log/cyberghost").join(paths::user_name());
    let newest = fs::read_dir(&dir).ok().and_then(|rd| {
        rd.flatten()
            .filter(|e| e.file_name().to_string_lossy().ends_with(".log"))
            .max_by_key(|e| e.metadata().and_then(|m| m.modified()).ok())
    });
    match newest {
        Some(e) => fs::read_to_string(e.path()).map(|t| tail(&t, 200)).unwrap_or_default(),
        None => String::new(),
    }
}

/// Server name from the last OpenVPN log ("remote = 'paris-s466-i03.cg-dialup.net'").
pub fn openvpn_log_server() -> Option<String> {
    let log = openvpn_log();
    log.lines().find_map(|l| {
        let idx = l.find("remote = '")?;
        let rest = &l[idx + 10..];
        let host = rest.split('\'').next()?;
        Some(host.split('.').next().unwrap_or(host).to_string())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compares_versions() {
        assert!(version_gt("1.6.1", "1.6.0"));
        assert!(version_gt("1.10.0", "1.9.9"));
        assert!(!version_gt("1.6.0", "1.6.0"));
    }
}
