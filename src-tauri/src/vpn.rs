//! Connection state machine and background monitor.

use crate::cli::CliClient;
use crate::geo;
use crate::helper::{self, HelperEvent};
use crate::models::{ConnectTarget, Phase, VpnStatus};
use crate::paths;
use crate::settings::{Session, Settings};
use crate::system;
use crate::tray;
use std::fs;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tauri::{AppHandle, Emitter, Manager};
use tauri_plugin_notification::NotificationExt;

pub struct AppState {
    pub cli: CliClient,
    pub status: Mutex<VpnStatus>,
    pub settings: Mutex<Settings>,
    /// Set when the user asked to disconnect (or cancel), so a disappearing
    /// tunnel is not reported as a lost connection.
    pub user_disconnect: AtomicBool,
    /// Serialises connect operations.
    pub busy: tokio::sync::Mutex<()>,
    pub tray: Mutex<Option<tray::TrayHandles>>,
    pub quitting: AtomicBool,
    pub last_wifi: Mutex<Option<String>>,
    pub sample: Mutex<Option<(Instant, u64, u64)>>,
    pub reconnect_attempts: AtomicU64,
    pub autostarted: bool,
    pub last_emitted: Mutex<String>,
}

impl AppState {
    pub fn new(autostarted: bool) -> Self {
        AppState {
            cli: CliClient::new(),
            status: Mutex::new(VpnStatus::default()),
            settings: Mutex::new(Settings::load()),
            user_disconnect: AtomicBool::new(false),
            busy: tokio::sync::Mutex::new(()),
            tray: Mutex::new(None),
            quitting: AtomicBool::new(false),
            last_wifi: Mutex::new(None),
            sample: Mutex::new(None),
            reconnect_attempts: AtomicU64::new(0),
            autostarted,
            last_emitted: Mutex::new(String::new()),
        }
    }

    pub fn settings(&self) -> Settings {
        self.settings.lock().unwrap().clone()
    }
}

pub fn now_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}

pub fn emit_status(app: &AppHandle) {
    let state = app.state::<AppState>();
    let status = state.status.lock().unwrap().clone();
    // The monitor ticks every second: skip identical updates.
    let json = serde_json::to_string(&status).unwrap_or_default();
    {
        let mut last = state.last_emitted.lock().unwrap();
        if *last == json {
            return;
        }
        *last = json;
    }
    let _ = app.emit("vpn-status", &status);
}

fn update_status(app: &AppHandle, f: impl FnOnce(&mut VpnStatus)) {
    {
        let state = app.state::<AppState>();
        let mut st = state.status.lock().unwrap();
        f(&mut st);
    }
    emit_status(app);
    tray::refresh(app);
}

pub fn notify(app: &AppHandle, title: &str, body: &str) {
    let enabled = app.state::<AppState>().settings.lock().unwrap().notifications;
    if !enabled {
        return;
    }
    let _ = app
        .notification()
        .builder()
        .title(title)
        .body(body)
        .icon("cyberghost-vpn-gui")
        .show();
}

// ---------------------------------------------------------------------------
// Tunnel detection
// ---------------------------------------------------------------------------

fn openvpn_running() -> bool {
    let Ok(entries) = fs::read_dir("/proc") else { return false };
    entries.flatten().any(|e| {
        let name = e.file_name();
        let is_pid = name.to_str().is_some_and(|s| s.bytes().all(|b| b.is_ascii_digit()));
        is_pid
            && fs::read_to_string(e.path().join("comm"))
                .map(|c| c.trim() == "openvpn")
                .unwrap_or(false)
    })
}

/// OpenVPN interfaces: classic tun devices and kernel DCO devices (DEVTYPE=ovpn).
fn is_openvpn_iface(dir: &Path, name: &str) -> bool {
    if name == paths::WG_IFACE {
        return false;
    }
    let numbered_tun = name.strip_prefix("tun").is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()));
    dir.join("tun_flags").exists()
        || numbered_tun
        || fs::read_to_string(dir.join("uevent")).map(|u| u.lines().any(|l| l == "DEVTYPE=ovpn")).unwrap_or(false)
}

fn tun_interface() -> Option<String> {
    let mut list: Vec<String> = fs::read_dir("/sys/class/net")
        .ok()?
        .flatten()
        .filter(|e| is_openvpn_iface(&e.path(), &e.file_name().to_string_lossy()))
        .map(|e| e.file_name().to_string_lossy().to_string())
        .collect();
    list.sort();
    list.into_iter().next()
}

/// (protocol, interface) of the active CyberGhost tunnel.
pub fn detect_tunnel() -> Option<(String, String)> {
    if Path::new(&format!("/sys/class/net/{}", paths::WG_IFACE)).exists() {
        return Some(("wireguard".into(), paths::WG_IFACE.into()));
    }
    if openvpn_running() {
        if let Some(iface) = tun_interface() {
            return Some(("openvpn".into(), iface));
        }
    }
    None
}

fn read_counter(iface: &str, name: &str) -> u64 {
    fs::read_to_string(format!("/sys/class/net/{iface}/statistics/{name}"))
        .ok()
        .and_then(|s| s.trim().parse().ok())
        .unwrap_or(0)
}

// ---------------------------------------------------------------------------
// Connecting
// ---------------------------------------------------------------------------

fn helper_args(protocol: &str, settings: &Settings, t: &ConnectTarget) -> Vec<String> {
    let mut a = vec!["connect".to_string(), "--protocol".into(), protocol.into()];
    if protocol == "openvpn" {
        a.push("--transport".into());
        a.push(if settings.transport == "tcp" { "tcp".into() } else { "udp".into() });
    }
    a.push("--type".into());
    a.push(t.server_type.clone());
    if let Some(s) = &t.service {
        a.push("--service".into());
        a.push(s.clone());
    }
    if let Some(c) = &t.country_code {
        a.push("--country".into());
        a.push(c.to_uppercase());
    }
    if let Some(c) = &t.city {
        a.push("--city".into());
        a.push(c.clone());
    }
    if let (Some(s), Some(_)) = (&t.server, &t.city) {
        a.push("--server".into());
        a.push(s.clone());
    }
    if settings.kill_switch {
        a.push("--killswitch".into());
        if settings.allow_lan {
            a.push("--allow-lan".into());
        }
    }
    a
}

/// Turns "Best location" into a concrete country (and least loaded city).
async fn resolve_target(app: &AppHandle, target: &ConnectTarget, protocol: &str) -> Result<ConnectTarget, String> {
    let state = app.state::<AppState>();
    let mut t = target.clone();
    if t.kind == "best" || t.country_code.is_none() {
        update_status(app, |s| s.progress = Some("Finding the best location".into()));
        let countries = state.cli.countries(protocol, &t.server_type).await?;
        let codes: Vec<String> = countries.iter().map(|c| c.code.clone()).collect();
        let home = state.settings.lock().unwrap().home_geo.clone();
        let code = geo::nearest_country(home.as_ref(), &codes).ok_or("No server location is available.")?;
        t.country_name = countries.iter().find(|c| c.code == code).map(|c| c.name.clone());
        t.country_code = Some(code);
        t.kind = "country".into();
    }
    if t.kind == "country" && t.city.is_none() && t.service.is_none() {
        let code = t.country_code.clone().unwrap_or_default();
        if let Ok(cities) = state.cli.cities(protocol, &t.server_type, &code, None).await {
            if let Some(best) = cities.iter().filter(|c| c.instances > 0).min_by_key(|c| c.load) {
                t.city = Some(best.name.clone());
            }
        }
    }
    Ok(t)
}

pub async fn connect(app: AppHandle, target: Option<ConnectTarget>) -> Result<VpnStatus, String> {
    let state = app.state::<AppState>();
    {
        let st = state.status.lock().unwrap();
        if matches!(st.phase, Phase::Connecting | Phase::Disconnecting) {
            return Err("Please wait for the current operation to finish.".into());
        }
    }
    let _busy = state.busy.lock().await;
    state.user_disconnect.store(false, Ordering::SeqCst);

    let settings = state.settings();
    let requested = target
        .or_else(|| settings.selected_target.clone())
        .unwrap_or_else(ConnectTarget::best);

    let previous_ip = state.status.lock().unwrap().public_ip.clone();
    update_status(&app, |s| {
        s.phase = Phase::Connecting;
        s.progress = Some("Preparing connection".into());
        s.last_error = None;
        s.target = Some(requested.clone());
        s.server = None;
        s.public_ip = previous_ip;
    });

    let protocols: Vec<&str> = match settings.protocol.as_str() {
        "openvpn" => vec!["openvpn"],
        "wireguard" => vec!["wireguard"],
        _ => vec!["wireguard", "openvpn"],
    };

    let mut last_error = String::from("The VPN connection could not be established.");
    let mut success = None;
    for (i, proto) in protocols.iter().enumerate() {
        if state.user_disconnect.load(Ordering::SeqCst) {
            break;
        }
        let resolved = match resolve_target(&app, &requested, proto).await {
            Ok(t) => t,
            Err(e) => {
                last_error = e;
                continue;
            }
        };
        if i > 0 {
            update_status(&app, |s| s.progress = Some(format!("Retrying with {}", if *proto == "openvpn" { "OpenVPN" } else { "WireGuard" })));
        }
        update_status(&app, |s| s.target = Some(resolved.clone()));
        let args = helper_args(proto, &settings, &resolved);
        let app2 = app.clone();
        let result = helper::run_helper(&args, None, move |ev| match ev {
            HelperEvent::Step(step) => update_status(&app2, |s| s.progress = Some(step)),
            HelperEvent::Server(server) => update_status(&app2, |s| s.server = Some(server)),
            HelperEvent::Line(line) => {
                let _ = app2.emit("vpn-log", &line);
                if let Some(step) = helper::friendly_step(&line) {
                    update_status(&app2, |s| s.progress = Some(step));
                }
            }
        })
        .await;
        match result {
            Ok(outcome) if outcome.ok => {
                success = Some((proto.to_string(), resolved, outcome));
                break;
            }
            Ok(outcome) => {
                last_error = outcome.message.unwrap_or(last_error);
                let auth_problem = last_error.contains("Authorization") || last_error.contains("not authorized");
                let account_problem = last_error.to_lowercase().contains("plan") || last_error.to_lowercase().contains("login");
                if auth_problem || account_problem {
                    break;
                }
            }
            Err(e) => {
                last_error = e;
                break;
            }
        }
    }

    let cancelled = state.user_disconnect.load(Ordering::SeqCst);
    match success {
        Some((protocol, resolved, outcome)) if !cancelled => {
            let iface = outcome.fields.get(1).cloned().or_else(|| detect_tunnel().map(|t| t.1));
            let server = outcome.server.clone().or(resolved.server.clone());
            let since = now_ms();
            *state.sample.lock().unwrap() = None;
            state.reconnect_attempts.store(0, Ordering::SeqCst);
            update_status(&app, |s| {
                s.phase = Phase::Connected;
                s.protocol = Some(protocol.clone());
                s.iface = iface;
                s.server = server.clone();
                s.target = Some(resolved.clone());
                s.connected_since = Some(since);
                s.progress = None;
                s.last_error = outcome.warnings.first().cloned();
                s.killswitch = outcome.killswitch.unwrap_or(false) || Path::new(paths::KS_MARKER).exists();
                s.blocked = false;
                s.rx_bytes = 0;
                s.tx_bytes = 0;
            });
            Session { protocol, server, target: Some(resolved.clone()), connected_since: since }.save();
            {
                let mut s = state.settings.lock().unwrap();
                s.remember_target(&requested);
                s.save();
            }
            notify(&app, "CyberGhost VPN", &format!("Connected to {}", resolved.label()));
            spawn_ip_refresh(app.clone(), Duration::from_millis(1500));
        }
        _ => {
            let ks = Path::new(paths::KS_MARKER).exists();
            update_status(&app, |s| {
                s.phase = Phase::Disconnected;
                s.protocol = None;
                s.iface = None;
                s.server = None;
                s.connected_since = None;
                s.progress = None;
                s.killswitch = ks;
                s.blocked = ks;
                s.last_error = if cancelled { None } else { Some(last_error.clone()) };
            });
            Session::clear();
            if !cancelled {
                notify(&app, "CyberGhost VPN", &format!("Connection failed: {last_error}"));
            }
            spawn_ip_refresh(app.clone(), Duration::from_millis(300));
        }
    }
    let status = state.status.lock().unwrap().clone();
    Ok(status)
}

pub async fn disconnect(app: AppHandle) -> Result<VpnStatus, String> {
    let state = app.state::<AppState>();
    state.user_disconnect.store(true, Ordering::SeqCst);
    let was_connecting = state.status.lock().unwrap().phase == Phase::Connecting;
    update_status(&app, |s| {
        if s.phase != Phase::Connecting {
            s.phase = Phase::Disconnecting;
        }
        s.progress = Some(if was_connecting { "Cancelling".into() } else { "Disconnecting".into() });
    });

    let app2 = app.clone();
    let result = helper::run_helper(&["disconnect".to_string()], None, move |ev| {
        if let HelperEvent::Line(line) = ev {
            let _ = app2.emit("vpn-log", &line);
        }
    })
    .await;

    if was_connecting {
        // The connect task finishes the state change once the CLI returns.
        let status = state.status.lock().unwrap().clone();
        return match result {
            Ok(o) if o.ok => Ok(status),
            Ok(o) => Err(o.message.unwrap_or_else(|| "Cancelling failed.".into())),
            Err(e) => Err(e),
        };
    }

    let tunnel = detect_tunnel();
    let ks = Path::new(paths::KS_MARKER).exists();
    let error = match &result {
        Ok(o) if o.ok => None,
        Ok(o) => o.message.clone(),
        Err(e) => Some(e.clone()),
    };
    if tunnel.is_none() {
        Session::clear();
        update_status(&app, |s| {
            s.phase = Phase::Disconnected;
            s.protocol = None;
            s.iface = None;
            s.server = None;
            s.connected_since = None;
            s.progress = None;
            s.rx_rate = 0.0;
            s.tx_rate = 0.0;
            s.killswitch = ks;
            s.blocked = ks;
            s.last_error = error.clone();
        });
        notify(&app, "CyberGhost VPN", "Disconnected. Your connection is no longer protected.");
        spawn_ip_refresh(app.clone(), Duration::from_millis(800));
    } else {
        update_status(&app, |s| {
            s.phase = Phase::Connected;
            s.progress = None;
            s.last_error = error.clone().or(Some("The VPN is still connected.".into()));
        });
    }
    let status = state.status.lock().unwrap().clone();
    match error {
        Some(e) if tunnel.is_some() => Err(e),
        _ => Ok(status),
    }
}

pub async fn unblock(app: AppHandle) -> Result<VpnStatus, String> {
    let outcome = helper::run_helper(&["killswitch-off".to_string()], None, |_| {}).await?;
    if !outcome.ok {
        return Err(outcome.message.unwrap_or_else(|| "The kill switch could not be disabled.".into()));
    }
    update_status(&app, |s| {
        s.killswitch = false;
        s.blocked = false;
        s.last_error = None;
    });
    spawn_ip_refresh(app.clone(), Duration::from_millis(500));
    let status = app.state::<AppState>().status.lock().unwrap().clone();
    Ok(status)
}

pub fn spawn_ip_refresh(app: AppHandle, delay: Duration) {
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(delay).await;
        refresh_public_ip(&app).await;
    });
}

pub async fn refresh_public_ip(app: &AppHandle) {
    let info = geo::lookup().await;
    let state = app.state::<AppState>();
    let (phase, blocked) = {
        let st = state.status.lock().unwrap();
        (st.phase, st.blocked)
    };
    if let Some(geo) = &info {
        // Never record the VPN exit as the user's own location.
        if phase == Phase::Disconnected && !blocked && detect_tunnel().is_none() {
            let mut s = state.settings.lock().unwrap();
            s.home_geo = Some(geo.clone());
            s.save();
        }
    }
    update_status(app, |s| s.public_ip = info);
}

// ---------------------------------------------------------------------------
// Monitor
// ---------------------------------------------------------------------------

pub fn start_monitor(app: AppHandle) {
    tauri::async_runtime::spawn(async move {
        let mut tick: u64 = 0;
        loop {
            tokio::time::sleep(Duration::from_secs(1)).await;
            tick += 1;
            monitor_tick(&app);
            if tick % 6 == 0 {
                wifi_check(&app).await;
            }
        }
    });
}

fn monitor_tick(app: &AppHandle) {
    let state = app.state::<AppState>();
    let tunnel = detect_tunnel();
    let ks = Path::new(paths::KS_MARKER).exists();
    let mut phase_changed = false;
    let mut lost = false;

    {
        let mut st = state.status.lock().unwrap();
        match st.phase {
            Phase::Connecting | Phase::Disconnecting => {}
            Phase::Connected => match &tunnel {
                None => {
                    lost = !state.user_disconnect.load(Ordering::SeqCst);
                    st.phase = Phase::Disconnected;
                    st.iface = None;
                    st.protocol = None;
                    st.connected_since = None;
                    st.rx_rate = 0.0;
                    st.tx_rate = 0.0;
                    st.server = None;
                    if lost {
                        st.last_error = Some("The VPN connection was lost.".into());
                    }
                    phase_changed = true;
                    Session::clear();
                }
                Some((proto, iface)) => {
                    st.protocol = Some(proto.clone());
                    st.iface = Some(iface.clone());
                }
            },
            Phase::Disconnected => {
                if let Some((proto, iface)) = &tunnel {
                    // A tunnel that is already up (app restarted, or started from the CLI).
                    let session = Session::load().filter(|s| &s.protocol == proto);
                    st.phase = Phase::Connected;
                    st.protocol = Some(proto.clone());
                    st.iface = Some(iface.clone());
                    st.last_error = None;
                    match session {
                        Some(s) => {
                            st.server = s.server;
                            st.target = s.target;
                            st.connected_since = Some(s.connected_since);
                        }
                        None => {
                            st.server = if proto == "openvpn" { system::openvpn_log_server() } else { None };
                            st.target = None;
                            st.connected_since = Some(now_ms());
                        }
                    }
                    phase_changed = true;
                }
            }
        }

        if st.phase == Phase::Connected {
            if let Some(iface) = st.iface.clone() {
                let rx = read_counter(&iface, "rx_bytes");
                let tx = read_counter(&iface, "tx_bytes");
                let now = Instant::now();
                let mut sample = state.sample.lock().unwrap();
                if let Some((at, prx, ptx)) = *sample {
                    let dt = now.duration_since(at).as_secs_f64().max(0.001);
                    st.rx_rate = rx.saturating_sub(prx) as f64 / dt;
                    st.tx_rate = tx.saturating_sub(ptx) as f64 / dt;
                }
                *sample = Some((now, rx, tx));
                st.rx_bytes = rx;
                st.tx_bytes = tx;
            }
        } else {
            *state.sample.lock().unwrap() = None;
        }
        st.killswitch = ks;
        st.blocked = ks && tunnel.is_none() && st.phase == Phase::Disconnected;
    }

    emit_status(app);
    if phase_changed {
        tray::refresh(app);
        spawn_ip_refresh(app.clone(), Duration::from_millis(1200));
    }
    if lost {
        let _ = app.emit("connection-lost", ());
        let settings = state.settings();
        let blocked = state.status.lock().unwrap().blocked;
        let body = if blocked {
            "The VPN connection was lost. The kill switch is blocking internet traffic to keep you safe."
        } else {
            "The VPN connection was lost. Your connection is not protected."
        };
        notify(app, "CyberGhost VPN", body);
        let attempts = state.reconnect_attempts.fetch_add(1, Ordering::SeqCst);
        if settings.auto_reconnect && attempts < 3 {
            let target = settings.last_target.clone();
            let app2 = app.clone();
            tauri::async_runtime::spawn(async move {
                tokio::time::sleep(Duration::from_secs(3)).await;
                let idle = app2.state::<AppState>().status.lock().unwrap().phase == Phase::Disconnected;
                if idle {
                    let _ = connect(app2, target).await;
                }
            });
        }
    }
}

/// Wi-Fi protection: connect when joining an unsecured Wi-Fi network.
async fn wifi_check(app: &AppHandle) {
    let state = app.state::<AppState>();
    let settings = state.settings();
    if settings.wifi_protection != "connect" || paths::which("nmcli").is_none() {
        return;
    }
    let Ok(out) = tokio::process::Command::new("nmcli")
        .args(["-t", "-f", "ACTIVE,SSID,SECURITY", "dev", "wifi"])
        .output()
        .await
    else {
        return;
    };
    let text = String::from_utf8_lossy(&out.stdout);
    let active = text.lines().find(|l| l.starts_with("yes:") || l.starts_with("oui:"));
    let current = active.map(|l| {
        let parts: Vec<&str> = l.splitn(3, ':').collect();
        let ssid = parts.get(1).copied().unwrap_or("").to_string();
        let security = parts.get(2).copied().unwrap_or("").trim().to_string();
        (ssid, security.is_empty() || security == "--")
    });
    let ssid = current.as_ref().map(|c| c.0.clone());
    let changed = {
        let mut last = state.last_wifi.lock().unwrap();
        let changed = *last != ssid;
        *last = ssid;
        changed
    };
    if let Some((name, unsecured)) = current {
        let idle = state.status.lock().unwrap().phase == Phase::Disconnected;
        if changed && unsecured && idle {
            notify(app, "CyberGhost VPN", &format!("Unsecured Wi-Fi \"{name}\" detected. Connecting to protect you."));
            let target = settings.last_target.clone();
            let _ = connect(app.clone(), target).await;
        }
    }
}

/// Auto-connect on launch (Smart rules).
pub fn schedule_auto_connect(app: AppHandle) {
    let settings = app.state::<AppState>().settings();
    if !settings.auto_connect {
        return;
    }
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(Duration::from_millis(2500 + settings.auto_connect_delay as u64 * 1000)).await;
        let state = app.state::<AppState>();
        let idle = state.status.lock().unwrap().phase == Phase::Disconnected;
        if !idle || !crate::account::account_info().logged_in || !helper::helper_available() {
            return;
        }
        let target = match settings.auto_connect_target.as_str() {
            "last" => settings.last_target.clone(),
            "selected" => settings.selected_target.clone(),
            _ => Some(ConnectTarget::best()),
        };
        let _ = connect(app.clone(), target).await;
    });
}
