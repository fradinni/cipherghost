//! Persistent GUI settings (~/.config/cyberghost-vpn-gui/settings.json).

use crate::models::{ConnectTarget, GeoInfo};
use crate::paths;
use serde::{Deserialize, Serialize};
use std::fs;

#[derive(Debug, Clone, Serialize, Deserialize)]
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

impl Settings {
    pub fn load() -> Settings {
        let path = paths::config_dir().join("settings.json");
        match fs::read_to_string(&path) {
            Ok(text) => serde_json::from_str(&text).unwrap_or_default(),
            Err(_) => Settings::default(),
        }
    }

    pub fn save(&self) {
        let dir = paths::config_dir();
        let _ = fs::create_dir_all(&dir);
        let path = dir.join("settings.json");
        let tmp = dir.join("settings.json.tmp");
        if let Ok(text) = serde_json::to_string_pretty(self) {
            if fs::write(&tmp, text).is_ok() {
                let _ = fs::rename(&tmp, &path);
            }
        }
    }

    /// Applies a partial JSON object of settings.
    pub fn merge(&mut self, patch: serde_json::Value) -> Result<(), String> {
        let mut current = serde_json::to_value(&*self).map_err(|e| e.to_string())?;
        if let (Some(obj), Some(p)) = (current.as_object_mut(), patch.as_object()) {
            for (k, v) in p {
                obj.insert(k.clone(), v.clone());
            }
        }
        *self = serde_json::from_value(current).map_err(|e| e.to_string())?;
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
#[serde(rename_all = "camelCase")]
pub struct Session {
    pub protocol: String,
    pub server: Option<String>,
    pub target: Option<ConnectTarget>,
    pub connected_since: u64,
}

impl Session {
    fn path() -> std::path::PathBuf {
        paths::config_dir().join("session.json")
    }

    pub fn load() -> Option<Session> {
        let text = fs::read_to_string(Self::path()).ok()?;
        serde_json::from_str(&text).ok()
    }

    pub fn save(&self) {
        let _ = fs::create_dir_all(paths::config_dir());
        if let Ok(text) = serde_json::to_string_pretty(self) {
            let _ = fs::write(Self::path(), text);
        }
    }

    pub fn clear() {
        let _ = fs::remove_file(Self::path());
    }
}
