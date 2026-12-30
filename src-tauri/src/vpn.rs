//! Connection state machine and background monitor.

use crate::cli::CliClient;
use crate::geo;
use crate::helper::{self, HelperEvent};
use crate::models::{ConnectTarget, Phase, VpnStatus};
use crate::paths;
use crate::settings::{Session, Settings};
use crate::system;
use crate::tray;
use crate::tunnel::{self, Tunnel};
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tauri::{AppHandle, Emitter, Manager};
use tauri_plugin_notification::NotificationExt;

const BUSY: &str = "Please wait for the current operation to finish.";
/// Seconds to wait before each automatic reconnection attempt.
const RECONNECT_DELAYS: [u64; 4] = [3, 10, 30, 60];
/// A WireGuard tunnel that sends but receives nothing for this long is dead.
const STALL_AFTER: Duration = Duration::from_secs(180);

static SEQ: AtomicU64 = AtomicU64::new(0);

/// Receive activity of the tunnel, to notice a peer that stopped answering.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StallState {
    rx: u64,
    tx: u64,
    /// When data was first sent after the last received byte.
    sending_since: Option<Instant>,
}

/// Returns the new state and whether data has been sent for `STALL_AFTER`
/// without anything coming back.
pub fn stall_check(prev: Option<StallState>, rx: u64, tx: u64, now: Instant) -> (StallState, bool) {
    match prev {
        Some(p) if rx == p.rx && tx >= p.tx => {
            let sending_since = p.sending_since.or((tx > p.tx).then_some(now));
            let stalled = sending_since.is_some_and(|s| now.duration_since(s) >= STALL_AFTER);
            (StallState { sending_since, ..p }, stalled)
        }
        _ => (StallState { rx, tx, sending_since: None }, false),
    }
}

struct Sample {
    iface: String,
    at: Instant,
    rx: u64,
    tx: u64,
    stall: StallState,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Origin {
    User,
    Reconnect { last: bool },
}

pub struct AppState {
    pub cli: CliClient,
    pub status: Mutex<VpnStatus>,
    pub settings: Mutex<Settings>,
    /// Serialises `update_settings` (its side effects run outside the lock).
    pub settings_write: tokio::sync::Mutex<()>,
    /// Set when the user asked to disconnect (or cancel), so a disappearing
    /// tunnel is not reported as a lost connection.
    pub user_disconnect: AtomicBool,
    /// Serialises connect operations.
    busy: tokio::sync::Mutex<()>,
    disconnecting: AtomicBool,
    pub tray: Mutex<Option<tray::TrayHandles>>,
    pub tray_available: AtomicBool,
    /// Last tray state handed to the main thread.
    pub tray_key: Mutex<String>,
    pub quitting: AtomicBool,
    /// Set after choosing to remove user data during uninstall; cleaned once
    /// more just before the process exits so background tasks cannot recreate it.
    pub remove_data_on_exit: AtomicBool,
    pub last_wifi: Mutex<Option<String>>,
    sample: Mutex<Option<Sample>>,
    /// Bumped to cancel a pending automatic reconnection.
    reconnect_gen: AtomicU64,
    /// Bumped by every public IP lookup; only the newest one is applied.
    ip_gen: AtomicU64,
    /// (iface, ifindex) of a tunnel that stopped responding: reported as
    /// disconnected until it goes away or the user connects again.
    ignored_tunnel: Mutex<Option<(String, Option<u32>)>>,
    pub autostarted: bool,
    last_emitted: Mutex<u64>,
}

impl AppState {
    pub fn new(autostarted: bool) -> Self {
        AppState {
            cli: CliClient::new(),
            status: Mutex::new(VpnStatus::default()),
            settings: Mutex::new(Settings::load()),
            settings_write: tokio::sync::Mutex::new(()),
            user_disconnect: AtomicBool::new(false),
            busy: tokio::sync::Mutex::new(()),
            disconnecting: AtomicBool::new(false),
            tray: Mutex::new(None),
            tray_available: AtomicBool::new(false),
            tray_key: Mutex::new(String::new()),
            quitting: AtomicBool::new(false),
            remove_data_on_exit: AtomicBool::new(false),
            last_wifi: Mutex::new(None),
            sample: Mutex::new(None),
            reconnect_gen: AtomicU64::new(0),
            ip_gen: AtomicU64::new(0),
            ignored_tunnel: Mutex::new(None),
            autostarted,
            last_emitted: Mutex::new(0),
        }
    }

    pub fn settings(&self) -> Settings {
        self.settings.lock().unwrap().clone()
    }

    pub fn status(&self) -> VpnStatus {
        self.status.lock().unwrap().clone()
    }

    pub(crate) fn cancel_reconnect(&self) {
        self.reconnect_gen.fetch_add(1, Ordering::SeqCst);
    }
}

pub fn now_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}

fn bump(st: &mut VpnStatus) {
    st.seq = SEQ.fetch_add(1, Ordering::SeqCst) + 1;
}

pub fn emit_status(app: &AppHandle) {
    let state = app.state::<AppState>();
    // Holding `last_emitted` while reading and emitting keeps events in order.
    let mut last = state.last_emitted.lock().unwrap();
    let status = state.status();
    if status.seq == *last {
        return;
    }
    *last = status.seq;
    let _ = app.emit("vpn-status", &status);
}

fn update_status(app: &AppHandle, f: impl FnOnce(&mut VpnStatus)) {
    {
        let state = app.state::<AppState>();
        let mut st = state.status.lock().unwrap();
        let before = st.clone();
        f(&mut st);
        if *st != before {
            bump(&mut st);
        }
    }
    emit_status(app);
    tray::refresh(app);
}

/// Changes and saves the settings, then emits "settings-changed".
pub fn save_settings(app: &AppHandle, f: impl FnOnce(&mut Settings) -> Result<(), String>) -> Result<Settings, String> {
    let state = app.state::<AppState>();
    let mut current = state.settings.lock().unwrap();
    let mut next = current.clone();
    f(&mut next)?;
    if next == *current {
        return Ok(next);
    }
    next.save()?;
    *current = next.clone();
    let _ = app.emit("settings-changed", &next);
    Ok(next)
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
        .icon("cipherghost")
        .show();
}

fn killswitch_marker() -> bool {
    Path::new(paths::KS_MARKER).exists()
}

/// The VPN tunnel, minus one that was declared dead.
fn visible_tunnel(state: &AppState) -> Option<Tunnel> {
    let found = tunnel::detect();
    let mut ignored = state.ignored_tunnel.lock().unwrap();
    if let (Some(t), Some((iface, index))) = (&found, ignored.as_ref()) {
        if *iface == t.iface && *index == tunnel::ifindex(&t.iface) {
            return None;
        }
    }
    *ignored = None;
    found
}

fn read_counter(iface: &str, name: &str) -> u64 {
    if !tunnel::valid_iface(iface) {
        return 0;
    }
    std::fs::read_to_string(format!("/sys/class/net/{iface}/statistics/{name}"))
        .ok()
        .and_then(|s| s.trim().parse().ok())
        .unwrap_or(0)
}

// ---------------------------------------------------------------------------
// Connecting
// ---------------------------------------------------------------------------

fn helper_args(protocol: &str, settings: &Settings, t: &ConnectTarget) -> Result<Vec<String>, String> {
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
    if let Some(s) = &t.server {
        if t.city.is_none() {
            return Err("This server cannot be used: its city is unknown.".into());
        }
        a.push("--server".into());
        a.push(s.clone());
    }
    if settings.kill_switch {
        a.push("--killswitch".into());
        if settings.allow_lan {
            a.push("--allow-lan".into());
        }
    }
    Ok(a)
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

fn log_events(app: &AppHandle) -> impl FnMut(HelperEvent) + Send + 'static {
    let app = app.clone();
    move |ev| {
        if let HelperEvent::Line(line) = ev {
            let _ = app.emit("vpn-log", &line);
        }
    }
}

pub async fn connect(app: AppHandle, target: Option<ConnectTarget>) -> Result<VpnStatus, String> {
    connect_with(app, target, Origin::User).await
}

async fn connect_with(app: AppHandle, target: Option<ConnectTarget>, origin: Origin) -> Result<VpnStatus, String> {
    let state = app.state::<AppState>();
    let _busy = state.busy.try_lock().map_err(|_| BUSY.to_string())?;
    let settings = state.settings();
    let requested = target
        .or_else(|| settings.selected_target.clone())
        .unwrap_or_else(ConnectTarget::best);
    {
        let mut st = state.status.lock().unwrap();
        if matches!(st.phase, Phase::Connecting | Phase::Disconnecting) {
            return Err(BUSY.into());
        }
        st.phase = Phase::Connecting;
        st.progress = Some("Preparing connection".into());
        st.last_error = None;
        st.target = Some(requested.clone());
        st.server = None;
        bump(&mut st);
    }
    if origin == Origin::User {
        state.cancel_reconnect();
    }
    state.user_disconnect.store(false, Ordering::SeqCst);
    *state.ignored_tunnel.lock().unwrap() = None;
    state.ip_gen.fetch_add(1, Ordering::SeqCst);
    emit_status(&app);
    tray::refresh(&app);

    let protocols: Vec<&str> = match settings.protocol.as_str() {
        "openvpn" => vec!["openvpn"],
        "wireguard" => vec!["wireguard"],
        _ => vec!["wireguard", "openvpn"],
    };

    let mut last_error = String::from("The VPN connection could not be established.");
    let mut success = None;
    let mut helper_cancelled = false;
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
        if state.user_disconnect.load(Ordering::SeqCst) {
            break;
        }
        if i > 0 {
            update_status(&app, |s| s.progress = Some(format!("Retrying with {}", if *proto == "openvpn" { "OpenVPN" } else { "WireGuard" })));
        }
        update_status(&app, |s| s.target = Some(resolved.clone()));
        let args = match helper_args(proto, &settings, &resolved) {
            Ok(a) => a,
            Err(e) => {
                last_error = e;
                break;
            }
        };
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
            Ok(outcome) if outcome.cancelled => {
                helper_cancelled = true;
                break;
            }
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

    let mut cancelled = helper_cancelled || state.user_disconnect.load(Ordering::SeqCst);
    if success.is_some() && cancelled {
        // The tunnel came up before the cancel reached the helper: undo it.
        update_status(&app, |s| s.progress = Some("Cancelling".into()));
        let _ = helper::run_helper(&["disconnect".to_string()], None, log_events(&app)).await;
        if tunnel::detect().is_some() {
            cancelled = false;
            state.user_disconnect.store(false, Ordering::SeqCst);
        } else {
            success = None;
        }
    }

    match success {
        Some((protocol, resolved, outcome)) => {
            let iface = outcome
                .fields
                .get(1)
                .cloned()
                .filter(|i| tunnel::valid_iface(i))
                .or_else(|| tunnel::detect().map(|t| t.iface));
            let server = outcome.server.clone().or(resolved.server.clone());
            let since = now_ms();
            let warning = outcome.warnings.first().cloned();
            *state.sample.lock().unwrap() = None;
            update_status(&app, |s| {
                s.phase = Phase::Connected;
                s.protocol = Some(protocol.clone());
                s.iface = iface.clone();
                s.server = server.clone();
                s.target = Some(resolved.clone());
                s.connected_since = Some(since);
                s.progress = None;
                s.last_error = warning;
                s.killswitch = outcome.killswitch.unwrap_or(false) || killswitch_marker();
                s.blocked = false;
                s.rx_bytes = 0;
                s.tx_bytes = 0;
            });
            let session = Session {
                protocol,
                server,
                target: Some(resolved.clone()),
                connected_since: since,
                ifindex: iface.as_deref().and_then(tunnel::ifindex),
                iface,
            };
            if let Err(e) = session.save() {
                eprintln!("cipherghost: {e}");
            }
            if origin == Origin::User {
                if let Err(e) = save_settings(&app, |s| {
                    s.remember_target(&requested);
                    Ok(())
                }) {
                    eprintln!("cipherghost: {e}");
                }
            }
            notify(&app, "CipherGhost", &format!("Connected to {}", resolved.label()));
            for w in &outcome.warnings {
                notify(&app, "CipherGhost", w);
            }
            spawn_ip_refresh(app.clone(), Duration::from_millis(1500));
        }
        None => {
            let ks = killswitch_marker();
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
            let report = match origin {
                Origin::User => true,
                Origin::Reconnect { last } => last,
            };
            if !cancelled && report {
                notify(&app, "CipherGhost", &format!("Connection failed: {last_error}"));
            }
            spawn_ip_refresh(app.clone(), Duration::from_millis(300));
        }
    }
    Ok(state.status())
}

struct FlagGuard<'a>(&'a AtomicBool);

impl Drop for FlagGuard<'_> {
    fn drop(&mut self) {
        self.0.store(false, Ordering::SeqCst);
    }
}

pub async fn disconnect(app: AppHandle) -> Result<VpnStatus, String> {
    let state = app.state::<AppState>();
    if state.disconnecting.swap(true, Ordering::SeqCst) {
        return Ok(state.status());
    }
    let _guard = FlagGuard(&state.disconnecting);
    state.cancel_reconnect();
    state.user_disconnect.store(true, Ordering::SeqCst);
    let was_connecting = {
        let mut st = state.status.lock().unwrap();
        let connecting = st.phase == Phase::Connecting;
        if !connecting {
            st.phase = Phase::Disconnecting;
        }
        st.progress = Some(if connecting { "Cancelling".into() } else { "Disconnecting".into() });
        bump(&mut st);
        connecting
    };
    emit_status(&app);
    tray::refresh(&app);

    let result = helper::run_helper(&["disconnect".to_string()], None, log_events(&app)).await;

    if was_connecting {
        // The connect task finishes the state change once the helper returns.
        return match result {
            Ok(o) if o.ok => Ok(state.status()),
            other => {
                // The cancel did not happen (e.g. authorization dismissed):
                // a connection that succeeds now is wanted after all.
                state.user_disconnect.store(false, Ordering::SeqCst);
                update_status(&app, |s| {
                    if s.phase == Phase::Connecting {
                        s.progress = Some("Connecting".into());
                    }
                });
                Err(match other {
                    Ok(o) => o.message.unwrap_or_else(|| "Cancelling failed.".into()),
                    Err(e) => e,
                })
            }
        };
    }

    let tunnel = tunnel::detect();
    let ks = killswitch_marker();
    let error = match &result {
        Ok(o) if o.ok => None,
        Ok(o) => o.message.clone().or(Some("Disconnecting failed.".into())),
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
        notify(&app, "CipherGhost", "Disconnected. Your connection is no longer protected.");
        spawn_ip_refresh(app.clone(), Duration::from_millis(800));
    } else {
        update_status(&app, |s| {
            s.phase = Phase::Connected;
            s.progress = None;
            s.last_error = error.clone().or(Some("The VPN is still connected.".into()));
        });
    }
    let status = state.status();
    match error {
        Some(e) if tunnel.is_some() => Err(e),
        None if tunnel.is_some() => Err("The VPN is still connected.".into()),
        _ => Ok(status),
    }
}

pub async fn unblock(app: AppHandle) -> Result<VpnStatus, String> {
    let outcome = helper::run_helper(&["killswitch-off".to_string()], None, |_| {}).await?;
    if !outcome.ok {
        return Err(outcome.message.unwrap_or_else(|| "The kill switch could not be disabled.".into()));
    }
    let state = app.state::<AppState>();
    state.cancel_reconnect();
    update_status(&app, |s| {
        s.killswitch = false;
        s.blocked = false;
        s.last_error = None;
    });
    spawn_ip_refresh(app.clone(), Duration::from_millis(500));
    Ok(state.status())
}

/// Runs a helper command in the background, ignoring the result.
fn spawn_helper(command: &'static str) {
    tauri::async_runtime::spawn(async move {
        let _ = helper::run_helper(&[command.to_string()], None, |_| {}).await;
    });
}

// ---------------------------------------------------------------------------
// Public IP
// ---------------------------------------------------------------------------

pub fn spawn_ip_refresh(app: AppHandle, delay: Duration) {
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(delay).await;
        refresh_public_ip(&app).await;
    });
}

/// True while the address seen by the internet is the user's own one.
fn home_network(state: &AppState) -> bool {
    let (phase, blocked) = {
        let st = state.status.lock().unwrap();
        (st.phase, st.blocked)
    };
    phase == Phase::Disconnected && !blocked && tunnel::detect().is_none()
}

pub async fn refresh_public_ip(app: &AppHandle) {
    let state = app.state::<AppState>();
    if state.status.lock().unwrap().blocked {
        // The kill switch drops the lookup anyway.
        update_status(app, |s| s.public_ip = None);
        return;
    }
    let gen = state.ip_gen.fetch_add(1, Ordering::SeqCst) + 1;
    let started_home = home_network(&state);
    let info = geo::lookup().await;
    if state.ip_gen.load(Ordering::SeqCst) != gen {
        return;
    }
    if let Some(geo) = &info {
        // Never record the VPN exit as the user's own location.
        let changed = state.settings.lock().unwrap().home_geo.as_ref() != Some(geo);
        if changed && started_home && home_network(&state) && state.ip_gen.load(Ordering::SeqCst) == gen {
            if let Err(e) = save_settings(app, |s| {
                s.home_geo = Some(geo.clone());
                Ok(())
            }) {
                eprintln!("cipherghost: {e}");
            }
        }
    }
    update_status(app, |s| s.public_ip = info);
}

// ---------------------------------------------------------------------------
// Monitor
// ---------------------------------------------------------------------------

pub fn start_monitor(app: AppHandle) {
    tauri::async_runtime::spawn(async move {
        loop {
            tokio::time::sleep(Duration::from_secs(1)).await;
            monitor_tick(&app);
        }
    });
}

struct Loss {
    target: Option<ConnectTarget>,
    stalled: bool,
}

fn mark_lost(st: &mut VpnStatus, message: &str) -> Option<ConnectTarget> {
    let target = st.target.clone();
    st.phase = Phase::Disconnected;
    st.iface = None;
    st.protocol = None;
    st.connected_since = None;
    st.rx_rate = 0.0;
    st.tx_rate = 0.0;
    st.server = None;
    st.progress = None;
    st.last_error = Some(message.into());
    target
}

fn monitor_tick(app: &AppHandle) {
    let state = app.state::<AppState>();
    let seen_phase = state.status.lock().unwrap().phase;
    let tunnel = visible_tunnel(&state);
    let ks = killswitch_marker();
    let user_disconnect = state.user_disconnect.load(Ordering::SeqCst);
    let mut phase_changed = false;
    let mut adopted = false;
    let mut loss: Option<Loss> = None;

    {
        let mut st = state.status.lock().unwrap();
        if st.phase != seen_phase {
            // A connect or disconnect finished during the detection: look again next tick.
            return;
        }
        let before = st.clone();
        match st.phase {
            Phase::Connecting | Phase::Disconnecting => {}
            Phase::Connected => match &tunnel {
                None => {
                    let target = mark_lost(&mut st, "The VPN connection was lost.");
                    if user_disconnect {
                        st.last_error = None;
                    } else {
                        loss = Some(Loss { target, stalled: false });
                    }
                    phase_changed = true;
                    Session::clear();
                }
                Some(t) => {
                    st.protocol = Some(t.protocol.clone());
                    st.iface = Some(t.iface.clone());
                }
            },
            Phase::Disconnected => {
                if let Some(t) = &tunnel {
                    // A tunnel that is already up (app restarted, or started from the CLI).
                    let index = tunnel::ifindex(&t.iface);
                    let session = Session::load().filter(|s| {
                        s.protocol == t.protocol && s.iface.as_deref() == Some(t.iface.as_str()) && s.ifindex.is_some() && s.ifindex == index
                    });
                    st.phase = Phase::Connected;
                    st.protocol = Some(t.protocol.clone());
                    st.iface = Some(t.iface.clone());
                    st.last_error = None;
                    st.progress = None;
                    match session {
                        Some(s) => {
                            st.server = s.server;
                            st.target = s.target;
                            st.connected_since = Some(s.connected_since);
                        }
                        None => {
                            st.server = if t.protocol == "openvpn" { system::openvpn_log_server() } else { None };
                            st.target = None;
                            st.connected_since = Some(now_ms());
                        }
                    }
                    phase_changed = true;
                    adopted = true;
                }
            }
        }

        let mut stalled = false;
        let mut sample = state.sample.lock().unwrap();
        match (st.phase, st.iface.clone()) {
            (Phase::Connected, Some(iface)) => {
                let rx = read_counter(&iface, "rx_bytes");
                let tx = read_counter(&iface, "tx_bytes");
                let now = Instant::now();
                let prev = sample.take().filter(|p| p.iface == iface);
                if let Some(p) = &prev {
                    let dt = now.duration_since(p.at).as_secs_f64().max(0.001);
                    st.rx_rate = rx.saturating_sub(p.rx) as f64 / dt;
                    st.tx_rate = tx.saturating_sub(p.tx) as f64 / dt;
                }
                let (stall, dead) = stall_check(prev.map(|p| p.stall), rx, tx, now);
                stalled = dead && st.protocol.as_deref() == Some("wireguard");
                *sample = Some(Sample { iface, at: now, rx, tx, stall });
                st.rx_bytes = rx;
                st.tx_bytes = tx;
            }
            _ => *sample = None,
        }
        drop(sample);

        if stalled {
            if let Some(t) = &tunnel {
                *state.ignored_tunnel.lock().unwrap() = Some((t.iface.clone(), tunnel::ifindex(&t.iface)));
            }
            let target = mark_lost(&mut st, "The VPN connection stopped responding.");
            loss = Some(Loss { target, stalled: true });
            phase_changed = true;
            Session::clear();
        }
        st.killswitch = ks;
        st.blocked = ks && st.phase == Phase::Disconnected && (tunnel.is_none() || stalled);
        if *st != before {
            bump(&mut st);
        }
    }

    emit_status(app);
    tray::refresh(app);
    if adopted {
        state.user_disconnect.store(false, Ordering::SeqCst);
        state.cancel_reconnect();
    }
    if phase_changed {
        spawn_ip_refresh(app.clone(), Duration::from_millis(1200));
    }
    if let Some(loss) = loss {
        handle_loss(app, loss);
    }
}

fn handle_loss(app: &AppHandle, loss: Loss) {
    let state = app.state::<AppState>();
    let _ = app.emit("connection-lost", ());
    let settings = state.settings();
    let blocked = state.status.lock().unwrap().blocked;
    let cause = if loss.stalled { "The VPN connection stopped responding." } else { "The VPN connection was lost." };
    let effect = if blocked {
        "The kill switch is blocking internet traffic to keep you safe."
    } else {
        "Your connection is not protected."
    };
    notify(app, "CipherGhost", &format!("{cause} {effect}"));
    if settings.auto_reconnect {
        start_reconnect(app, loss.target.or(settings.last_target));
    } else if !blocked {
        // A dead tunnel still captures all traffic: take it down. After an
        // abrupt drop, repair what the tunnel left behind (DNS, IPv6).
        let command = if loss.stalled { "disconnect" } else { "cleanup" };
        spawn_helper(command);
    }
}

fn reconnect_wanted(app: &AppHandle, gen: u64) -> bool {
    let state = app.state::<AppState>();
    state.reconnect_gen.load(Ordering::SeqCst) == gen
        && !state.user_disconnect.load(Ordering::SeqCst)
        && !state.quitting.load(Ordering::SeqCst)
        && state.status.lock().unwrap().phase == Phase::Disconnected
        && state.settings.lock().unwrap().auto_reconnect
}

/// Reconnects to the dropped location, with growing delays between attempts.
fn start_reconnect(app: &AppHandle, target: Option<ConnectTarget>) {
    let state = app.state::<AppState>();
    let gen = state.reconnect_gen.fetch_add(1, Ordering::SeqCst) + 1;
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        let mut attempted = false;
        for (i, delay) in RECONNECT_DELAYS.iter().enumerate() {
            tokio::time::sleep(Duration::from_secs(*delay)).await;
            if !reconnect_wanted(&app, gen) {
                return;
            }
            if !tunnel::has_default_route() {
                continue;
            }
            attempted = true;
            let last = i + 1 == RECONNECT_DELAYS.len();
            let _ = connect_with(app.clone(), target.clone(), Origin::Reconnect { last }).await;
            if app.state::<AppState>().status.lock().unwrap().phase == Phase::Connected {
                return;
            }
        }
        if !attempted && reconnect_wanted(&app, gen) {
            notify(&app, "CipherGhost", "Automatic reconnection stopped: there is no network connection.");
        }
    });
}

/// Auto-connect on launch (Smart rules).
pub fn schedule_auto_connect(app: AppHandle) {
    let initial = app.state::<AppState>().settings();
    if !initial.auto_connect {
        return;
    }
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(Duration::from_millis(2500 + initial.auto_connect_delay as u64 * 1000)).await;
        let state = app.state::<AppState>();
        let settings = state.settings();
        let idle = state.status.lock().unwrap().phase == Phase::Disconnected;
        if !settings.auto_connect || !idle || !crate::account::account_info().logged_in || !helper::helper_available() {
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

#[cfg(test)]
mod tests {
    use super::*;

    fn target(server: Option<&str>, city: Option<&str>) -> ConnectTarget {
        ConnectTarget {
            kind: "server".into(),
            server_type: "traffic".into(),
            country_code: Some("fr".into()),
            city: city.map(String::from),
            server: server.map(String::from),
            ..Default::default()
        }
    }

    #[test]
    fn builds_helper_arguments() {
        let s = Settings { kill_switch: true, transport: "tcp".into(), ..Default::default() };
        let a = helper_args("openvpn", &s, &target(Some("paris-s1-i1"), Some("Paris"))).unwrap();
        assert_eq!(
            a.join(" "),
            "connect --protocol openvpn --transport tcp --type traffic --country FR --city Paris --server paris-s1-i1 --killswitch --allow-lan"
        );
        assert!(helper_args("wireguard", &s, &target(Some("paris-s1-i1"), None)).is_err());
    }

    #[test]
    fn detects_a_stalled_tunnel() {
        let t0 = Instant::now();
        let at = |s: u64| t0 + Duration::from_secs(s);
        // Idle tunnel: nothing sent, nothing received.
        let (mut st, dead) = stall_check(None, 100, 100, at(0));
        assert!(!dead);
        for s in 1..400 {
            let (next, dead) = stall_check(Some(st), 100, 100, at(s));
            assert!(!dead);
            st = next;
        }
        // Sending after a long idle period starts the clock only now.
        let (next, dead) = stall_check(Some(st), 100, 150, at(400));
        assert!(!dead);
        st = next;
        let (next, dead) = stall_check(Some(st), 100, 300, at(579));
        assert!(!dead);
        st = next;
        let (next, dead) = stall_check(Some(st), 100, 300, at(580));
        assert!(dead);
        // Anything received resets it.
        let (next, dead) = stall_check(Some(next), 101, 300, at(581));
        assert!(!dead);
        assert_eq!(next.sending_since, None);
        // Counters that went backwards (new interface) reset it too.
        let (next, dead) = stall_check(Some(st), 100, 10, at(900));
        assert!(!dead && next.sending_since.is_none());
    }
}
