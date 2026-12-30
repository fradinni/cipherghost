//! Wi-Fi protection: connect when joining an unsecured Wi-Fi network.

use crate::models::Phase;
use crate::paths;
use crate::vpn::{self, AppState};
use std::process::Stdio;
use std::time::Duration;
use tauri::{AppHandle, Manager};

const INTERVAL: Duration = Duration::from_secs(6);
const NMCLI_TIMEOUT: Duration = Duration::from_secs(5);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WifiNetwork {
    pub ssid: String,
    pub unsecured: bool,
}

/// Splits a line of `nmcli -t -e yes` output on unescaped colons.
pub fn split_terse(line: &str) -> Vec<String> {
    let mut fields = vec![String::new()];
    let mut chars = line.chars();
    while let Some(c) = chars.next() {
        match c {
            '\\' => {
                if let Some(next) = chars.next() {
                    fields.last_mut().unwrap().push(next);
                }
            }
            ':' => fields.push(String::new()),
            _ => fields.last_mut().unwrap().push(c),
        }
    }
    fields
}

/// Open networks and WEP (broken encryption) count as unsecured.
pub fn is_unsecured(security: &str) -> bool {
    let s = security.trim();
    s.is_empty() || s == "--" || s.split_whitespace().all(|t| t.eq_ignore_ascii_case("WEP"))
}

/// The network in use, from `nmcli -t -e yes -f IN-USE,SSID,SECURITY device wifi list`.
pub fn parse_active(text: &str) -> Option<WifiNetwork> {
    text.lines().find_map(|line| {
        let f = split_terse(line.trim_end_matches('\r'));
        if f.len() < 3 || f[0].trim() != "*" {
            return None;
        }
        Some(WifiNetwork { ssid: f[1].clone(), unsecured: is_unsecured(&f[2..].join(":")) })
    })
}

async fn active_network() -> Option<Option<WifiNetwork>> {
    let nmcli = paths::which("nmcli")?;
    let output = tokio::process::Command::new(nmcli)
        .args(["-t", "-e", "yes", "-f", "IN-USE,SSID,SECURITY", "device", "wifi", "list", "--rescan", "no"])
        .env("LC_ALL", "C")
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .output();
    let out = tokio::time::timeout(NMCLI_TIMEOUT, output).await.ok()?.ok()?;
    if !out.status.success() {
        return None;
    }
    Some(parse_active(&String::from_utf8_lossy(&out.stdout)))
}

async fn check(app: &AppHandle) {
    let state = app.state::<AppState>();
    let settings = state.settings();
    if settings.wifi_protection != "connect" {
        return;
    }
    let Some(current) = active_network().await else { return };
    let ssid = current.as_ref().map(|c| c.ssid.clone());
    let changed = {
        let mut last = state.last_wifi.lock().unwrap();
        let changed = *last != ssid;
        *last = ssid;
        changed
    };
    let Some(network) = current else { return };
    let idle = state.status.lock().unwrap().phase == Phase::Disconnected;
    if changed && network.unsecured && idle {
        vpn::notify(app, "CyberGhost VPN", &format!("Unsecured Wi-Fi \"{}\" detected. Connecting to protect you.", network.ssid));
        let app = app.clone();
        let target = settings.last_target.clone();
        tauri::async_runtime::spawn(async move {
            if let Err(e) = vpn::connect(app.clone(), target).await {
                vpn::notify(&app, "CyberGhost VPN", &e);
            }
        });
    }
}

pub fn start(app: AppHandle) {
    tauri::async_runtime::spawn(async move {
        loop {
            tokio::time::sleep(INTERVAL).await;
            check(&app).await;
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_escaped_fields() {
        assert_eq!(split_terse(r"*:My\:Net\\Home:WPA2"), vec!["*", r"My:Net\Home", "WPA2"]);
        assert_eq!(split_terse(" :Cafe:"), vec![" ", "Cafe", ""]);
    }

    #[test]
    fn finds_the_active_network() {
        let text = " :Neighbour:WPA2\n*:Cafe\\:Free:\n :Other:WEP\n";
        assert_eq!(parse_active(text), Some(WifiNetwork { ssid: "Cafe:Free".into(), unsecured: true }));
        assert_eq!(parse_active("*:Home:WPA1 WPA2\n").map(|n| n.unsecured), Some(false));
        assert_eq!(parse_active("*:Old:WEP\n").map(|n| n.unsecured), Some(true));
        assert_eq!(parse_active("*:Open:--\n").map(|n| n.unsecured), Some(true));
        assert_eq!(parse_active("*:Office:WPA2 802.1X\n").map(|n| n.unsecured), Some(false));
        assert_eq!(parse_active(" :A:WPA2\n"), None);
        assert_eq!(parse_active(""), None);
    }
}
