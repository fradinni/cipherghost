//! Data types shared with the web UI.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "camelCase")]
pub struct ConnectTarget {
    /// "best" | "country" | "city" | "server" | "service"
    pub kind: String,
    /// "traffic" | "torrent" | "streaming"
    #[serde(default = "default_server_type")]
    pub server_type: String,
    #[serde(default)]
    pub country_code: Option<String>,
    #[serde(default)]
    pub country_name: Option<String>,
    #[serde(default)]
    pub city: Option<String>,
    #[serde(default)]
    pub server: Option<String>,
    #[serde(default)]
    pub service: Option<String>,
}

fn default_server_type() -> String {
    "traffic".into()
}

impl ConnectTarget {
    pub fn best() -> Self {
        ConnectTarget { kind: "best".into(), server_type: "traffic".into(), ..Default::default() }
    }

    pub fn label(&self) -> String {
        if self.kind == "best" {
            return "Best location".into();
        }
        if let Some(s) = &self.service {
            return s.clone();
        }
        let country = self
            .country_name
            .clone()
            .or_else(|| self.country_code.clone())
            .unwrap_or_default();
        match (&self.server, &self.city) {
            (Some(server), _) => server.clone(),
            (None, Some(city)) => format!("{city}, {country}"),
            _ => country,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct GeoInfo {
    pub ip: String,
    #[serde(default)]
    pub city: Option<String>,
    #[serde(default)]
    pub region: Option<String>,
    #[serde(default)]
    pub country: Option<String>,
    #[serde(default)]
    pub org: Option<String>,
    #[serde(default)]
    pub lat: Option<f64>,
    #[serde(default)]
    pub lon: Option<f64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Country {
    pub code: String,
    pub name: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct City {
    pub name: String,
    pub instances: u32,
    pub load: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Server {
    pub name: String,
    pub city: String,
    pub load: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CountryCities {
    pub code: String,
    pub cities: Vec<City>,
}

/// The cities of every country of one server type, for search and per-country load.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CityIndex {
    pub protocol: String,
    pub server_type: String,
    /// Unix time in seconds; 0 when the index was never built.
    pub updated: u64,
    /// False when some countries could not be listed.
    pub complete: bool,
    pub countries: Vec<CountryCities>,
    /// Set in replies while a newer index is being built.
    #[serde(default, skip_deserializing)]
    pub building: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StreamingService {
    pub name: String,
    pub country_code: String,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum Phase {
    Disconnected,
    Connecting,
    Connected,
    Disconnecting,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VpnStatus {
    /// Incremented on every change, so the UI can drop out-of-order updates.
    pub seq: u64,
    pub phase: Phase,
    pub protocol: Option<String>,
    pub iface: Option<String>,
    pub server: Option<String>,
    pub target: Option<ConnectTarget>,
    /// Unix time in milliseconds.
    pub connected_since: Option<u64>,
    pub rx_bytes: u64,
    pub tx_bytes: u64,
    pub rx_rate: f64,
    pub tx_rate: f64,
    pub killswitch: bool,
    /// Kill switch active while no tunnel is up: internet traffic is blocked.
    pub blocked: bool,
    pub progress: Option<String>,
    pub last_error: Option<String>,
    pub public_ip: Option<GeoInfo>,
}

impl Default for VpnStatus {
    fn default() -> Self {
        VpnStatus {
            seq: 0,
            phase: Phase::Disconnected,
            protocol: None,
            iface: None,
            server: None,
            target: None,
            connected_since: None,
            rx_bytes: 0,
            tx_bytes: 0,
            rx_rate: 0.0,
            tx_rate: 0.0,
            killswitch: false,
            blocked: false,
            progress: None,
            last_error: None,
            public_ip: None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct AccountInfo {
    pub logged_in: bool,
    pub username: Option<String>,
    pub device_name: Option<String>,
    pub configured: bool,
}

#[derive(Debug, Clone, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct Environment {
    pub app_version: String,
    pub cli_installed: bool,
    pub cli_version: Option<String>,
    pub bundled_cli_version: Option<String>,
    pub cli_update_available: bool,
    pub helper_installed: bool,
    pub helper_outdated: bool,
    pub policy_installed: bool,
    pub openvpn: bool,
    pub wireguard: bool,
    pub nft: bool,
    pub pkexec: bool,
    pub is_appimage: bool,
    pub payload_available: bool,
    pub home_ok: bool,
    pub distro: String,
    /// True when something must be installed before the VPN can work.
    pub needs_setup: bool,
    pub missing: Vec<String>,
}
