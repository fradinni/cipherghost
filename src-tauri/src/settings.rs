//! Persistent GUI settings (~/.config/cyberghost-vpn-gui/settings.json).

use crate::models::{ConnectTarget, GeoInfo};
use crate::paths;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::fs;
use std::path::Path;

pub const MAX_AUTO_CONNECT_DELAY: u32 = 600;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Settings {
    /// "auto" (WireGuard, falling back to OpenVPN) | "wireguard" | "openvpn"
    pub protocol: String,
    /// OpenVPN transport: "udp" | "tcp"
    pub transport: String,
    pub kill_switch: bool,
    pub allow_lan: bool,
    pub auto_connect: bool,
    /// "best" | "last" | "selected"
    pub auto_connect_target: String,
    pub auto_connect_delay: u32,
    pub auto_reconnect: bool,
    pub launch_at_startup: bool,
    pub start_minimized: bool,
    pub close_to_tray: bool,
    pub notifications: bool,
    /// "dark" | "light"
    pub theme: String,
    pub system_titlebar: bool,
    /// "off" | "connect"
    pub wifi_protection: String,
    pub favorites: Vec<ConnectTarget>,
    pub recents: Vec<ConnectTarget>,
    pub last_target: Option<ConnectTarget>,
    /// The location shown in the "Connect to" pill; None means "Best location".
    pub selected_target: Option<ConnectTarget>,
    pub home_geo: Option<GeoInfo>,
    pub expanded: bool,
    pub onboarding_done: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            protocol: "auto".into(),
            transport: "udp".into(),
            kill_switch: false,
            allow_lan: true,
            auto_connect: false,
            auto_connect_target: "best".into(),
            auto_connect_delay: 0,
            auto_reconnect: true,
            launch_at_startup: false,
            start_minimized: false,
            close_to_tray: true,
            notifications: true,
            theme: "dark".into(),
            system_titlebar: false,
            wifi_protection: "off".into(),
            favorites: default_favorites(),
            recents: Vec::new(),
            last_target: None,
            selected_target: None,
            home_geo: None,
            expanded: false,
            onboarding_done: false,
        }
    }
}

fn default_favorites() -> Vec<ConnectTarget> {
    [("FR", "France"), ("DE", "Germany"), ("US", "United States")]
        .into_iter()
        .map(|(code, name)| ConnectTarget {
            kind: "country".into(),
            server_type: "traffic".into(),
            country_code: Some(code.into()),
            country_name: Some(name.into()),
            ..Default::default()
        })
        .collect()
}

fn one_of(field: &str, value: &str, allowed: &[&str]) -> Result<(), String> {
    if allowed.contains(&value) {
        Ok(())
    } else {
        Err(format!("Invalid value \"{value}\" for {field} (expected one of: {}).", allowed.join(", ")))
    }
}

fn check_target(t: &ConnectTarget) -> Result<(), String> {
    one_of("target kind", &t.kind, &["best", "country", "city", "server", "service"])?;
    one_of("server type", &t.server_type, &["traffic", "torrent", "streaming"])
}

/// Parses JSON that should hold a `T`, keeping every top-level field that is
/// valid when the whole object is not. Returns the value and whether it had
/// to be repaired.
fn recover<T: DeserializeOwned + Serialize + Default>(text: &str, valid: impl Fn(&T) -> bool) -> (T, bool) {
    if let Ok(v) = serde_json::from_str::<T>(text) {
        if valid(&v) {
            return (v, false);
        }
    }
    let Ok(Value::Object(fields)) = serde_json::from_str::<Value>(text) else {
        return (T::default(), true);
    };
    let Ok(Value::Object(mut merged)) = serde_json::to_value(T::default()) else {
        return (T::default(), true);
    };
    for (k, v) in fields {
        if !merged.contains_key(&k) {
            continue;
        }
        let mut candidate = merged.clone();
        candidate.insert(k, v);
        if let Ok(parsed) = serde_json::from_value::<T>(Value::Object(candidate.clone())) {
            if valid(&parsed) {
                merged = candidate;
            }
        }
    }
    (serde_json::from_value(Value::Object(merged)).unwrap_or_default(), true)
}

/// Loads a JSON file tolerantly; a damaged file is kept as `<name>.bad`.
fn load_file<T: DeserializeOwned + Serialize + Default>(path: &Path, valid: impl Fn(&T) -> bool) -> Option<T> {
    let text = match fs::read_to_string(path) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return None,
        Err(e) => {
            eprintln!("cyberghost-vpn-gui: cannot read {}: {e}", path.display());
            return None;
        }
    };
    let (value, repaired) = recover(&text, valid);
    if repaired {
        let bad = path.with_extension("json.bad");
        eprintln!(
            "cyberghost-vpn-gui: {} is damaged; recovered the readable settings (original kept as {})",
            path.display(),
            bad.display()
        );
        if let Err(e) = fs::copy(path, &bad) {
            eprintln!("cyberghost-vpn-gui: cannot back up {}: {e}", path.display());
        }
    }
    Some(value)
}

fn save_file<T: Serialize>(path: &Path, value: &T) -> Result<(), String> {
    let text = serde_json::to_string_pretty(value).map_err(|e| e.to_string())?;
    paths::write_private(path, text.as_bytes()).map_err(|e| format!("Cannot save {}: {e}", path.display()))
}

impl Settings {
    fn path() -> std::path::PathBuf {
        paths::config_dir().join("settings.json")
    }

    pub fn load() -> Settings {
        load_file(&Self::path(), |s: &Settings| s.validate().is_ok()).unwrap_or_default()
    }

    pub fn save(&self) -> Result<(), String> {
        save_file(&Self::path(), self)
    }

    pub fn validate(&self) -> Result<(), String> {
        one_of("protocol", &self.protocol, &["auto", "wireguard", "openvpn"])?;
        one_of("transport", &self.transport, &["udp", "tcp"])?;
        one_of("autoConnectTarget", &self.auto_connect_target, &["best", "last", "selected"])?;
        one_of("theme", &self.theme, &["dark", "light"])?;
        one_of("wifiProtection", &self.wifi_protection, &["off", "connect"])?;
        if self.auto_connect_delay > MAX_AUTO_CONNECT_DELAY {
            return Err(format!("autoConnectDelay must be at most {MAX_AUTO_CONNECT_DELAY} seconds."));
        }
        self.favorites
            .iter()
            .chain(&self.recents)
            .chain(&self.last_target)
            .chain(&self.selected_target)
            .try_for_each(check_target)
    }

    /// Applies a partial JSON object of settings. Unknown keys and invalid
    /// values are rejected and leave the settings unchanged.
    pub fn merge(&mut self, patch: Value) -> Result<(), String> {
        let Value::Object(patch) = patch else {
            return Err("Settings must be a JSON object.".into());
        };
        let Value::Object(mut current) = serde_json::to_value(&*self).map_err(|e| e.to_string())? else {
            return Err("Settings are not an object.".into());
        };
        let unknown: Vec<&String> = patch.keys().filter(|k| !current.contains_key(*k)).collect();
        if !unknown.is_empty() {
            let names: Vec<&str> = unknown.iter().map(|k| k.as_str()).collect();
            return Err(format!("Unknown setting: {}.", names.join(", ")));
        }
        for (k, v) in patch {
            current.insert(k, v);
        }
        if let Some(delay) = current.get("autoConnectDelay").and_then(Value::as_u64) {
            current.insert("autoConnectDelay".into(), Value::from(delay.min(MAX_AUTO_CONNECT_DELAY as u64)));
        }
        let next: Settings = serde_json::from_value(Value::Object(current)).map_err(|e| format!("Invalid settings: {e}"))?;
        next.validate()?;
        *self = next;
        Ok(())
    }

    pub fn remember_target(&mut self, target: &ConnectTarget) {
        if target.kind == "best" {
            return;
        }
        self.last_target = Some(target.clone());
        self.recents.retain(|t| t != target);
        self.recents.insert(0, target.clone());
        self.recents.truncate(5);
    }

    pub fn helper_protocol(&self) -> &str {
        match self.protocol.as_str() {
            "openvpn" => "openvpn",
            _ => "wireguard",
        }
    }
}

/// Information about the running connection, so the GUI can show the right
/// server and duration after a restart.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct Session {
    pub protocol: String,
    pub server: Option<String>,
    pub target: Option<ConnectTarget>,
    pub connected_since: u64,
    pub iface: Option<String>,
    pub ifindex: Option<u32>,
}

impl Session {
    fn path() -> std::path::PathBuf {
        paths::config_dir().join("session.json")
    }

    pub fn load() -> Option<Session> {
        load_file(&Self::path(), |_: &Session| true)
    }

    pub fn save(&self) -> Result<(), String> {
        save_file(&Self::path(), self)
    }

    pub fn clear() {
        if let Err(e) = fs::remove_file(Self::path()) {
            if e.kind() != std::io::ErrorKind::NotFound {
                eprintln!("cyberghost-vpn-gui: cannot remove the session file: {e}");
            }
        }
    }
}

/// Stores small JSON documents (e.g. the last server lists) in the config dir.
pub fn save_cache<T: Serialize>(name: &str, value: &T) -> Result<(), String> {
    save_file(&paths::config_dir().join("cache").join(name), value)
}

pub fn load_cache<T: DeserializeOwned>(name: &str) -> Option<T> {
    let text = fs::read_to_string(paths::config_dir().join("cache").join(name)).ok()?;
    serde_json::from_str(&text).ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn valid(s: &Settings) -> bool {
        s.validate().is_ok()
    }

    #[test]
    fn recovers_valid_fields_from_a_damaged_file() {
        let text = r#"{"protocol":"openvpn","killSwitch":"yes","theme":"light","transport":"bogus","favorites":[],"autoConnectDelay":5}"#;
        let (s, repaired): (Settings, bool) = recover(text, valid);
        assert!(repaired);
        assert_eq!(s.protocol, "openvpn");
        assert_eq!(s.theme, "light");
        assert_eq!(s.transport, "udp");
        assert!(!s.kill_switch);
        assert!(s.favorites.is_empty());
        assert_eq!(s.auto_connect_delay, 5);

        let (d, repaired): (Settings, bool) = recover("not json", valid);
        assert!(repaired);
        assert_eq!(d, Settings::default());

        let good = serde_json::to_string(&Settings { theme: "light".into(), ..Default::default() }).unwrap();
        let (g, repaired): (Settings, bool) = recover(&good, valid);
        assert!(!repaired);
        assert_eq!(g.theme, "light");
    }

    #[test]
    fn merge_validates_and_rejects_unknown_keys() {
        let mut s = Settings::default();
        assert!(s.merge(json!({"theme": "light", "killSwitch": true})).is_ok());
        assert_eq!(s.theme, "light");
        assert!(s.kill_switch);

        let before = s.clone();
        assert!(s.merge(json!({"protocol": "ipsec"})).is_err());
        assert!(s.merge(json!({"wifiProtection": "always"})).is_err());
        assert!(s.merge(json!({"themeColor": "red"})).unwrap_err().contains("themeColor"));
        assert!(s.merge(json!({"killSwitch": "on"})).is_err());
        assert!(s.merge(json!({"selectedTarget": {"kind": "planet", "serverType": "traffic"}})).is_err());
        assert!(s.merge(json!(["theme"])).is_err());
        assert_eq!(s, before);

        assert!(s.merge(json!({"autoConnectDelay": 99999})).is_ok());
        assert_eq!(s.auto_connect_delay, MAX_AUTO_CONNECT_DELAY);
    }

    #[test]
    fn session_tolerates_old_files() {
        let (s, repaired): (Session, bool) = recover(r#"{"protocol":"wireguard","connectedSince":5}"#, |_| true);
        assert!(!repaired);
        assert_eq!(s.protocol, "wireguard");
        assert_eq!(s.iface, None);
        let (s, repaired): (Session, bool) = recover(r#"{"protocol":"openvpn","connectedSince":"x","iface":"tun0"}"#, |_| true);
        assert!(repaired);
        assert_eq!((s.protocol.as_str(), s.connected_since, s.iface.as_deref()), ("openvpn", 0, Some("tun0")));
    }
}
