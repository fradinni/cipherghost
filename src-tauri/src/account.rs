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
    let Ok(text) = fs::read_to_string(path) else {
        return AccountInfo::default();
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

/// Logs out locally: removes the stored password and the cached API token.
/// The device registration is kept so logging in again reuses it.
pub fn logout() -> Result<(), String> {
    let home = paths::cg_home();
    let path = home.join("config.ini");
    if let Ok(text) = fs::read_to_string(&path) {
        let mut out = String::new();
        let mut in_account = false;
        for line in text.lines() {
            let t = line.trim();
            if t.starts_with('[') {
                in_account = t.eq_ignore_ascii_case("[account]");
            }
            if in_account && t.split('=').next().map(|k| k.trim().eq_ignore_ascii_case("password")) == Some(true) {
                out.push_str("password = \n");
            } else {
                out.push_str(line);
                out.push('\n');
            }
        }
        fs::write(&path, out).map_err(|e| format!("Cannot update {}: {e}", path.display()))?;
    }
    let _ = fs::remove_file(home.join("token"));
    Ok(())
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
}
