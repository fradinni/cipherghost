//! Account state, read from the CLI configuration (~/.cyberghost/config.ini).

use crate::models::AccountInfo;
use crate::paths;
use std::collections::HashMap;
use std::fs;

pub type Ini = HashMap<String, HashMap<String, String>>;

pub fn parse_ini(text: &str) -> Ini {
    let mut ini: Ini = HashMap::new();
    let mut section = String::new();
    for line in text.lines() {
        let t = line.trim();
        if t.is_empty() || t.starts_with('#') || t.starts_with(';') {
            continue;
        }
        if t.starts_with('[') && t.ends_with(']') {
            section = t[1..t.len() - 1].trim().to_lowercase();
            ini.entry(section.clone()).or_default();
            continue;
        }
        if let Some((k, v)) = t.split_once('=') {
            ini.entry(section.clone())
                .or_default()
                .insert(k.trim().to_lowercase(), v.trim().to_string());
        }
    }
    ini
}

fn get<'a>(ini: &'a Ini, section: &str, key: &str) -> Option<&'a str> {
    ini.get(section).and_then(|s| s.get(key)).map(String::as_str).filter(|v| !v.is_empty())
}

pub fn account_info() -> AccountInfo {
    let path = paths::cg_home().join("config.ini");
    let text = match fs::read_to_string(&path) {
        Ok(t) => t,
        Err(e) => {
            if e.kind() != std::io::ErrorKind::NotFound {
                eprintln!("cyberghost-vpn-gui: cannot read {}: {e}", path.display());
            }
            return AccountInfo::default();
        }
    };
    let ini = parse_ini(&text);
    let username = get(&ini, "account", "username").map(String::from);
    let has_password = get(&ini, "account", "password").is_some();
    let has_device = get(&ini, "device", "token").is_some() && get(&ini, "device", "secret").is_some();
    AccountInfo {
        logged_in: username.is_some() && has_password && has_device,
        username,
        device_name: get(&ini, "device", "name").map(String::from),
        configured: has_device,
    }
}

/// The CLI configuration with the `[account]` password emptied.
pub fn blank_password(text: &str) -> String {
    let mut out = String::new();
    let mut in_account = false;
    for line in text.lines() {
        let t = line.trim();
        if t.starts_with('[') {
            in_account = t.eq_ignore_ascii_case("[account]");
        }
        let is_password = t.split_once('=').is_some_and(|(k, _)| k.trim().eq_ignore_ascii_case("password"));
        if in_account && is_password {
            out.push_str("password = \n");
        } else {
            out.push_str(line);
            out.push('\n');
        }
    }
    out
}

/// Logs out locally: removes the stored password and the cached API token.
/// The device registration is kept so logging in again reuses it.
pub fn logout() -> Result<(), String> {
    let home = paths::cg_home();
    let path = home.join("config.ini");
    match fs::symlink_metadata(&path) {
        Ok(m) if m.file_type().is_symlink() => {
            return Err(format!("{} is a symbolic link; refusing to modify it.", path.display()));
        }
        Ok(_) => {
            let text = fs::read_to_string(&path).map_err(|e| format!("Cannot read {}: {e}", path.display()))?;
            paths::write_private(&path, blank_password(&text).as_bytes())
                .map_err(|e| format!("Cannot update {}: {e}", path.display()))?;
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(format!("Cannot read {}: {e}", path.display())),
    }
    match fs::remove_file(home.join("token")) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(format!("Cannot remove the CyberGhost token: {e}")),
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_cli_config() {
        let ini = parse_ini("[account]\nusername = me\npassword = \n\n[device]\nname = box\ntoken = t\nsecret = s\n");
        assert_eq!(get(&ini, "account", "username"), Some("me"));
        assert_eq!(get(&ini, "account", "password"), None);
        assert_eq!(get(&ini, "device", "token"), Some("t"));
    }

    #[test]
    fn blanks_only_the_account_password() {
        let text = "[account]\nusername = me\nPassword=sample\n[device]\npassword = keep\nsecret = s";
        let out = blank_password(text);
        assert_eq!(out, "[account]\nusername = me\npassword = \n[device]\npassword = keep\nsecret = s\n");
        let ini = parse_ini(&out);
        assert_eq!(get(&ini, "account", "password"), None);
        assert_eq!(get(&ini, "device", "password"), Some("keep"));
    }
}
