mod account;
mod cli;
mod geo;
mod helper;
mod models;
mod paths;
mod settings;
mod system;
mod tray;
mod vpn;

use helper::HelperEvent;
use models::{AccountInfo, City, ConnectTarget, Country, Environment, Phase, Server, StreamingService, VpnStatus};
use serde::Serialize;
use settings::Settings;
use std::sync::atomic::Ordering;
use std::time::Duration;
use tauri::{AppHandle, Emitter, LogicalSize, Manager, State, WebviewWindow, WindowEvent};
use vpn::AppState;

const COMPACT: (f64, f64) = (380.0, 660.0);
const EXPANDED: (f64, f64) = (1140.0, 680.0);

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

#[tauri::command]
fn bootstrap(state: State<'_, AppState>) -> Bootstrap {
    Bootstrap {
        environment: system::environment(),
        account: account::account_info(),
        settings: state.settings(),
        status: state.status.lock().unwrap().clone(),
        user: paths::user_name(),
        autostarted: state.autostarted,
    }
}

#[tauri::command]
fn get_environment() -> Environment {
    system::environment()
}

#[tauri::command]
fn get_account() -> AccountInfo {
    account::account_info()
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

#[tauri::command]
async fn run_system_uninstall(app: AppHandle) -> Result<OperationResult, String> {
    let outcome = system::run_uninstall(progress_emitter(&app, "setup-progress")).await?;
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
        let info = account::account_info();
        if info.logged_in {
            return Ok(info);
        }
        return Err("The login succeeded but the CyberGhost configuration is incomplete.".into());
    }
    Err(outcome.message.unwrap_or_else(|| "Login failed.".into()))
}

#[tauri::command]
async fn logout(app: AppHandle) -> Result<AccountInfo, String> {
    let phase = app.state::<AppState>().status.lock().unwrap().phase;
    if phase != Phase::Disconnected {
        let _ = vpn::disconnect(app.clone()).await;
    }
    account::logout()?;
    app.state::<AppState>().cli.clear_cache();
    Ok(account::account_info())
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
    state.status.lock().unwrap().clone()
}

#[tauri::command]
async fn refresh_ip(app: AppHandle) -> Result<VpnStatus, String> {
    vpn::refresh_public_ip(&app).await;
    let status = app.state::<AppState>().status.lock().unwrap().clone();
    Ok(status)
}

#[tauri::command]
fn get_settings(state: State<'_, AppState>) -> Settings {
    state.settings()
}

#[tauri::command]
fn update_settings(app: AppHandle, patch: serde_json::Value) -> Result<Settings, String> {
    let state = app.state::<AppState>();
    let (before, after) = {
        let mut s = state.settings.lock().unwrap();
        let before = s.clone();
        s.merge(patch)?;
        s.save();
        (before, s.clone())
    };
    if before.launch_at_startup != after.launch_at_startup {
        system::set_autostart(after.launch_at_startup)?;
    }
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

fn apply_window_mode(w: &WebviewWindow, expanded: bool) {
    let (width, height) = if expanded { EXPANDED } else { COMPACT };
    let _ = w.set_resizable(true);
    let _ = w.set_max_size(None::<LogicalSize<f64>>);
    let _ = w.set_min_size(None::<LogicalSize<f64>>);
    let _ = w.set_size(LogicalSize::new(width, height));
    if expanded {
        let _ = w.set_min_size(Some(LogicalSize::new(980.0, 600.0)));
    } else {
        let _ = w.set_min_size(Some(LogicalSize::new(width, 600.0)));
        let _ = w.set_max_size(Some(LogicalSize::new(width, 2000.0)));
    }
}

#[tauri::command]
fn set_window_mode(app: AppHandle, expanded: bool) {
    if let Some(w) = app.get_webview_window("main") {
        apply_window_mode(&w, expanded);
    }
    let state = app.state::<AppState>();
    let mut s = state.settings.lock().unwrap();
    s.expanded = expanded;
    s.save();
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Logs {
    openvpn: String,
}

#[tauri::command]
fn get_logs() -> Logs {
    Logs { openvpn: system::openvpn_log() }
}

#[tauri::command]
async fn quit_app(app: AppHandle, disconnect: bool) {
    let state = app.state::<AppState>();
    state.quitting.store(true, Ordering::SeqCst);
    if disconnect && state.status.lock().unwrap().phase != Phase::Disconnected {
        let _ = vpn::disconnect(app.clone()).await;
    }
    app.exit(0);
}

#[tauri::command]
fn hide_window(app: AppHandle) {
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.hide();
    }
}

/// Quit from the tray or the window: ask first when the VPN is connected.
pub fn request_quit(app: &AppHandle) {
    let state = app.state::<AppState>();
    let phase = state.status.lock().unwrap().phase;
    if phase == Phase::Disconnected {
        state.quitting.store(true, Ordering::SeqCst);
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

    // WebKitGTK's DMA-BUF renderer shows a blank window with some GPU drivers.
    if std::env::var_os("WEBKIT_DISABLE_DMABUF_RENDERER").is_none() && std::env::var_os("CGVPN_KEEP_DMABUF").is_none() {
        std::env::set_var("WEBKIT_DISABLE_DMABUF_RENDERER", "1");
    }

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
                    return;
                }
                api.prevent_close();
                let close_to_tray = state.settings.lock().unwrap().close_to_tray;
                if close_to_tray {
                    let _ = window.hide();
                } else {
                    request_quit(app);
                }
            }
        })
        .setup(move |app| {
            let handle = app.handle().clone();
            if let Err(e) = tray::create(&handle) {
                eprintln!("cyberghost-vpn-gui: system tray unavailable: {e}");
            }
            let settings = app.state::<AppState>().settings();
            if let Some(w) = app.get_webview_window("main") {
                let _ = w.set_decorations(settings.system_titlebar);
                let logged_in = account::account_info().logged_in;
                apply_window_mode(&w, settings.expanded && logged_in);
                let hidden = start_hidden || (autostarted && settings.start_minimized);
                if !hidden {
                    let _ = w.show();
                    let _ = w.set_focus();
                }
            }
            if settings.launch_at_startup {
                let _ = system::set_autostart(true);
            }
            vpn::start_monitor(handle.clone());
            vpn::spawn_ip_refresh(handle.clone(), Duration::from_millis(200));
            vpn::schedule_auto_connect(handle);
            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("error while running CyberGhost VPN");
}
