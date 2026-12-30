mod account;
mod cli;
mod geo;
mod helper;
mod models;
mod paths;
mod settings;
mod system;
mod tray;
mod tunnel;
mod uninstall;
mod vpn;
mod wifi;

use helper::HelperEvent;
use models::{AccountInfo, City, CityIndex, ConnectTarget, Country, Environment, Phase, Server, StreamingService, VpnStatus};
use serde::Serialize;
use settings::Settings;
use std::sync::atomic::Ordering;
use std::time::Duration;
use tauri::{AppHandle, Emitter, LogicalSize, Manager, State, WebviewWindow, WindowEvent};
use vpn::AppState;

const COMPACT: (f64, f64) = (380.0, 660.0);
const EXPANDED: (f64, f64) = (1040.0, 700.0);

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Bootstrap {
    environment: Environment,
    account: AccountInfo,
    settings: Settings,
    status: VpnStatus,
    user: String,
    autostarted: bool,
}

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
struct ProgressEvent {
    kind: &'static str,
    text: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct OperationResult {
    ok: bool,
    message: Option<String>,
    log: Vec<String>,
}

fn protocol_of(state: &AppState) -> String {
    state.settings.lock().unwrap().helper_protocol().to_string()
}

async fn blocking<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> Result<T, String> {
    tauri::async_runtime::spawn_blocking(f).await.map_err(|e| e.to_string())
}

#[tauri::command]
async fn bootstrap(app: AppHandle) -> Result<Bootstrap, String> {
    let (environment, account) = blocking(|| (system::environment(), account::account_info())).await?;
    let state = app.state::<AppState>();
    Ok(Bootstrap {
        environment,
        account,
        settings: state.settings(),
        status: state.status(),
        user: paths::user_name(),
        autostarted: state.autostarted,
    })
}

#[tauri::command]
async fn get_environment() -> Result<Environment, String> {
    blocking(system::environment).await
}

#[tauri::command]
async fn get_account() -> Result<AccountInfo, String> {
    blocking(account::account_info).await
}

fn progress_emitter(app: &AppHandle, event: &'static str) -> impl FnMut(HelperEvent) + Send + 'static {
    let app = app.clone();
    move |ev| {
        let payload = match ev {
            HelperEvent::Step(t) => ProgressEvent { kind: "step", text: t },
            HelperEvent::Server(t) => ProgressEvent { kind: "line", text: t },
            HelperEvent::Line(t) => match helper::friendly_step(&t) {
                Some(step) => {
                    let _ = app.emit(event, ProgressEvent { kind: "line", text: t });
                    ProgressEvent { kind: "step", text: step }
                }
                None => ProgressEvent { kind: "line", text: t },
            },
        };
        let _ = app.emit(event, payload);
    }
}

#[tauri::command]
async fn run_system_setup(app: AppHandle) -> Result<OperationResult, String> {
    let outcome = system::run_setup(progress_emitter(&app, "setup-progress")).await?;
    let state = app.state::<AppState>();
    state.cli.clear_cache();
    Ok(OperationResult { ok: outcome.ok, message: outcome.message, log: outcome.log })
}

fn cleanup_before_exit(app: &AppHandle) {
    let state = app.state::<AppState>();
    if state.remove_data_on_exit.load(Ordering::SeqCst) {
        let _ = crate::uninstall::cleanup_user_data();
    }
}

#[tauri::command]
async fn run_system_uninstall(app: AppHandle, remove_data: bool) -> Result<OperationResult, String> {
    let state = app.state::<AppState>();
    // Stop the monitor from reconnecting while the tunnel is being removed,
    // and restore the state if the uninstall does not happen after all.
    let was_quitting = state.quitting.swap(true, Ordering::SeqCst);
    let was_user_disconnect = state.user_disconnect.swap(true, Ordering::SeqCst);
    state.cancel_reconnect();
    let result = system::run_uninstall(progress_emitter(&app, "setup-progress"), remove_data).await;
    let outcome = match result {
        Ok(outcome) if outcome.ok => {
            if remove_data {
                state.remove_data_on_exit.store(true, Ordering::SeqCst);
            }
            let close_app = app.clone();
            tauri::async_runtime::spawn(async move {
                tokio::time::sleep(Duration::from_millis(1500)).await;
                let st = close_app.state::<AppState>();
                cleanup_before_exit(&close_app);
                st.quitting.store(true, Ordering::SeqCst);
                close_app.exit(0);
            });
            outcome
        }
        Ok(outcome) => {
            state.quitting.store(was_quitting, Ordering::SeqCst);
            state.user_disconnect.store(was_user_disconnect, Ordering::SeqCst);
            outcome
        }
        Err(e) => {
            state.quitting.store(was_quitting, Ordering::SeqCst);
            state.user_disconnect.store(was_user_disconnect, Ordering::SeqCst);
            return Err(e);
        }
    };
    Ok(OperationResult { ok: outcome.ok, message: outcome.message, log: outcome.log })
}

#[tauri::command]
async fn login(app: AppHandle, username: String, password: String) -> Result<AccountInfo, String> {
    let username = username.trim().to_string();
    if username.is_empty() || password.is_empty() {
        return Err("Please enter your username and password.".into());
    }
    if username.contains('\n') || password.contains('\n') {
        return Err("Invalid characters in username or password.".into());
    }
    let stdin = format!("{username}\n{password}\n");
    let outcome = helper::run_helper(&["login".to_string()], Some(stdin), progress_emitter(&app, "login-progress")).await?;
    let state = app.state::<AppState>();
    state.cli.clear_cache();
    if outcome.ok {
        let info = blocking(account::account_info).await?;
        if info.logged_in {
            return Ok(info);
        }
        return Err("The login succeeded but the VPN account configuration is incomplete.".into());
    }
    Err(outcome.message.unwrap_or_else(|| "Login failed.".into()))
}

/// Disconnects when a tunnel is up; fails if it is still up afterwards.
async fn ensure_disconnected(app: &AppHandle) -> Result<(), String> {
    let phase = app.state::<AppState>().status().phase;
    if phase == Phase::Disconnected && tunnel::detect().is_none() {
        return Ok(());
    }
    vpn::disconnect(app.clone()).await?;
    if tunnel::detect().is_some() {
        return Err("The VPN is still connected.".into());
    }
    Ok(())
}

#[tauri::command]
async fn logout(app: AppHandle) -> Result<AccountInfo, String> {
    ensure_disconnected(&app).await.map_err(|e| format!("Disconnect before logging out: {e}"))?;
    blocking(account::logout).await??;
    app.state::<AppState>().cli.clear_cache();
    blocking(account::account_info).await
}

#[tauri::command]
async fn list_countries(state: State<'_, AppState>, server_type: String) -> Result<Vec<Country>, String> {
    let protocol = protocol_of(&state);
    state.cli.countries(&protocol, &server_type).await
}

#[tauri::command]
async fn list_streaming_services(state: State<'_, AppState>) -> Result<Vec<StreamingService>, String> {
    let protocol = protocol_of(&state);
    state.cli.streaming_services(&protocol).await
}

#[tauri::command]
async fn list_cities(
    state: State<'_, AppState>,
    server_type: String,
    country_code: String,
    service: Option<String>,
) -> Result<Vec<City>, String> {
    let protocol = protocol_of(&state);
    state.cli.cities(&protocol, &server_type, &country_code, service.as_deref()).await
}

#[tauri::command]
async fn list_servers(
    state: State<'_, AppState>,
    server_type: String,
    country_code: String,
    city: String,
    service: Option<String>,
) -> Result<Vec<Server>, String> {
    let protocol = protocol_of(&state);
    state.cli.servers(&protocol, &server_type, &country_code, &city, service.as_deref()).await
}

/// The last city index; a stale one is rebuilt in the background and sent
/// with the `city-index` event when it is ready.
#[tauri::command]
async fn city_index(app: AppHandle, server_type: String) -> Result<CityIndex, String> {
    let state = app.state::<AppState>();
    let protocol = protocol_of(&state);
    let server_type = if server_type == "torrent" { "torrent" } else { "traffic" }.to_string();
    let mut index = state.cli.city_index(&protocol, &server_type);
    if state.cli.index_stale(&index) && state.cli.start_indexing(&protocol, &server_type) {
        let app = app.clone();
        let (protocol, server_type) = (protocol.clone(), server_type.clone());
        tauri::async_runtime::spawn(async move {
            let state = app.state::<AppState>();
            // The CLI rewrites its token file on every call: stay out of the way of a connection.
            let busy = || matches!(state.status().phase, Phase::Connecting | Phase::Disconnecting);
            let partial = |index: &CityIndex| {
                let _ = app.emit("city-index", index);
            };
            match state.cli.build_city_index(&protocol, &server_type, busy, partial).await {
                Ok(index) => {
                    let _ = app.emit("city-index", &index);
                }
                Err(e) => {
                    eprintln!("cipherghost: city index: {e}");
                    let _ = app.emit("city-index", &state.cli.city_index(&protocol, &server_type));
                }
            }
        });
    }
    index.building = state.cli.is_indexing(&protocol, &server_type);
    Ok(index)
}

#[tauri::command]
fn refresh_lists(state: State<'_, AppState>) {
    state.cli.clear_cache();
}

#[tauri::command]
async fn connect(app: AppHandle, target: Option<ConnectTarget>) -> Result<VpnStatus, String> {
    vpn::connect(app, target).await
}

#[tauri::command]
async fn disconnect(app: AppHandle) -> Result<VpnStatus, String> {
    vpn::disconnect(app).await
}

#[tauri::command]
async fn unblock_killswitch(app: AppHandle) -> Result<VpnStatus, String> {
    vpn::unblock(app).await
}

#[tauri::command]
fn get_status(state: State<'_, AppState>) -> VpnStatus {
    state.status()
}

#[tauri::command]
async fn refresh_ip(app: AppHandle) -> Result<VpnStatus, String> {
    vpn::refresh_public_ip(&app).await;
    Ok(app.state::<AppState>().status())
}

#[tauri::command]
fn get_settings(state: State<'_, AppState>) -> Settings {
    state.settings()
}

/// Validates and applies a partial settings object. Nothing is saved when a
/// side effect (autostart file) fails.
#[tauri::command]
async fn update_settings(app: AppHandle, patch: serde_json::Value) -> Result<Settings, String> {
    let state = app.state::<AppState>();
    let _serial = state.settings_write.lock().await;
    let before = state.settings();
    let mut preview = before.clone();
    preview.merge(patch.clone())?;
    let autostart_changed = before.launch_at_startup != preview.launch_at_startup;
    if autostart_changed {
        let enabled = preview.launch_at_startup;
        blocking(move || system::set_autostart(enabled)).await??;
    }
    let after = match vpn::save_settings(&app, |s| s.merge(patch)) {
        Ok(s) => s,
        Err(e) => {
            if autostart_changed {
                let enabled = before.launch_at_startup;
                if let Err(undo) = blocking(move || system::set_autostart(enabled)).await? {
                    eprintln!("cipherghost: {undo}");
                }
            }
            return Err(e);
        }
    };
    if before.system_titlebar != after.system_titlebar {
        if let Some(w) = app.get_webview_window("main") {
            let _ = w.set_decorations(after.system_titlebar);
        }
    }
    if before.protocol != after.protocol {
        state.cli.clear_cache();
    }
    tray::refresh(&app);
    Ok(after)
}

// The layout adapts to the width: the mode only picks the size the window opens with.
fn apply_window_mode(w: &WebviewWindow, expanded: bool) {
    let (width, height) = if expanded { EXPANDED } else { COMPACT };
    let _ = w.set_resizable(true);
    let _ = w.set_max_size(None::<LogicalSize<f64>>);
    let _ = w.set_min_size(Some(LogicalSize::new(COMPACT.0, 560.0)));
    let _ = w.set_size(LogicalSize::new(width, height));
}

#[tauri::command]
async fn set_window_mode(app: AppHandle, expanded: bool) -> Result<(), String> {
    if let Some(w) = app.get_webview_window("main") {
        apply_window_mode(&w, expanded);
    }
    vpn::save_settings(&app, |s| {
        s.expanded = expanded;
        Ok(())
    })
    .map(|_| ())
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Logs {
    openvpn: String,
}

#[tauri::command]
async fn get_logs() -> Result<Logs, String> {
    blocking(|| Logs { openvpn: system::openvpn_log() }).await
}

/// Quits the app; with `disconnect`, only once the VPN is really down.
#[tauri::command]
async fn quit_app(app: AppHandle, disconnect: bool) -> Result<(), String> {
    if disconnect {
        ensure_disconnected(&app).await?;
    }
    app.state::<AppState>().quitting.store(true, Ordering::SeqCst);
    cleanup_before_exit(&app);
    app.exit(0);
    Ok(())
}

#[tauri::command]
fn hide_window(app: AppHandle) {
    let tray = app.state::<AppState>().tray_available.load(Ordering::SeqCst);
    if let Some(w) = app.get_webview_window("main") {
        // Without a tray icon a hidden window could not be brought back.
        let _ = if tray { w.hide() } else { w.minimize() };
    }
}

/// Quit from the tray or the window: ask first when the VPN is connected.
pub fn request_quit(app: &AppHandle) {
    let state = app.state::<AppState>();
    let phase = state.status.lock().unwrap().phase;
    if phase == Phase::Disconnected {
        state.quitting.store(true, Ordering::SeqCst);
        cleanup_before_exit(app);
        app.exit(0);
        return;
    }
    tray::show_main_window(app);
    let _ = app.emit("quit-requested", ());
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let args: Vec<String> = std::env::args().collect();
    let autostarted = args.iter().any(|a| a == "--autostart");
    let start_hidden = args.iter().any(|a| a == "--minimized" || a == "--hidden");

    tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            tray::show_main_window(app);
        }))
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_opener::init())
        .manage(AppState::new(autostarted))
        .invoke_handler(tauri::generate_handler![
            bootstrap,
            get_environment,
            get_account,
            run_system_setup,
            run_system_uninstall,
            login,
            logout,
            list_countries,
            list_streaming_services,
            list_cities,
            list_servers,
            city_index,
            refresh_lists,
            connect,
            disconnect,
            unblock_killswitch,
            get_status,
            refresh_ip,
            get_settings,
            update_settings,
            set_window_mode,
            get_logs,
            quit_app,
            hide_window,
        ])
        .on_window_event(|window, event| {
            if let WindowEvent::CloseRequested { api, .. } = event {
                let app = window.app_handle();
                let state = app.state::<AppState>();
                if state.quitting.load(Ordering::SeqCst) {
                    cleanup_before_exit(app);
                    return;
                }
                api.prevent_close();
                let close_to_tray = state.settings.lock().unwrap().close_to_tray;
                if close_to_tray && state.tray_available.load(Ordering::SeqCst) {
                    let _ = window.hide();
                } else {
                    request_quit(app);
                }
            }
        })
        .setup(move |app| {
            let handle = app.handle().clone();
            if let Err(e) = tray::create(&handle) {
                eprintln!("cipherghost: system tray unavailable: {e}");
            }
            let state = app.state::<AppState>();
            let tray = state.tray_available.load(Ordering::SeqCst);
            let settings = state.settings();
            if let Some(w) = app.get_webview_window("main") {
                let _ = w.set_decorations(settings.system_titlebar);
                let logged_in = account::account_info().logged_in;
                apply_window_mode(&w, settings.expanded && logged_in);
                let hidden = tray && (start_hidden || (autostarted && settings.start_minimized));
                if !hidden {
                    let _ = w.show();
                    let _ = w.set_focus();
                }
            }
            if settings.launch_at_startup {
                // Refresh the path (the AppImage may have moved); a removed
                // entry means the user turned autostart off elsewhere.
                let result = if system::autostart_exists() {
                    system::set_autostart(true)
                } else {
                    vpn::save_settings(&handle, |s| {
                        s.launch_at_startup = false;
                        Ok(())
                    })
                    .map(|_| ())
                };
                if let Err(e) = result {
                    eprintln!("cipherghost: {e}");
                }
            }
            vpn::start_monitor(handle.clone());
            wifi::start(handle.clone());
            vpn::spawn_ip_refresh(handle.clone(), Duration::from_millis(200));
            vpn::schedule_auto_connect(handle);
            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("error while running CipherGhost");
}
