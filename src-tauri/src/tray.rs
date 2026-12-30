//! System tray icon and menu.

use crate::models::Phase;
use crate::vpn::{self, AppState};
use tauri::image::Image;
use tauri::menu::{Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Emitter, Manager, Wry};

pub struct TrayHandles {
    pub tray: TrayIcon<Wry>,
    pub status: MenuItem<Wry>,
    pub toggle: MenuItem<Wry>,
    pub last_key: String,
}

fn icon_for(phase: Phase, blocked: bool) -> Option<Image<'static>> {
    let bytes: &'static [u8] = match phase {
        Phase::Connected => include_bytes!("../icons/tray-connected.png"),
        Phase::Connecting | Phase::Disconnecting => include_bytes!("../icons/tray-connecting.png"),
        Phase::Disconnected if blocked => include_bytes!("../icons/tray-blocked.png"),
        Phase::Disconnected => include_bytes!("../icons/tray-disconnected.png"),
    };
    Image::from_bytes(bytes).ok()
}

pub fn show_main_window(app: &AppHandle) {
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.unminimize();
        let _ = w.show();
        let _ = w.set_focus();
    }
}

pub fn toggle_main_window(app: &AppHandle) {
    if let Some(w) = app.get_webview_window("main") {
        if w.is_visible().unwrap_or(false) && w.is_focused().unwrap_or(false) {
            let _ = w.hide();
        } else {
            show_main_window(app);
        }
    }
}

pub fn create(app: &AppHandle) -> tauri::Result<()> {
    let status = MenuItem::with_id(app, "status", "Not connected", false, None::<&str>)?;
    let show = MenuItem::with_id(app, "show", "Show CyberGhost VPN", true, None::<&str>)?;
    let toggle = MenuItem::with_id(app, "toggle", "Connect to Best location", true, None::<&str>)?;
    let settings = MenuItem::with_id(app, "settings", "Settings", true, None::<&str>)?;
    let quit = MenuItem::with_id(app, "quit", "Quit CyberGhost VPN", true, None::<&str>)?;
    let menu = Menu::with_items(
        app,
        &[
            &status,
            &PredefinedMenuItem::separator(app)?,
            &show,
            &toggle,
            &settings,
            &PredefinedMenuItem::separator(app)?,
            &quit,
        ],
    )?;

    let mut builder = TrayIconBuilder::with_id("main")
        .tooltip("CyberGhost VPN - Not connected")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| match event.id.as_ref() {
            "show" => show_main_window(app),
            "settings" => {
                show_main_window(app);
                let _ = app.emit("open-settings", ());
            }
            "toggle" => {
                let app = app.clone();
                tauri::async_runtime::spawn(async move {
                    let phase = app.state::<AppState>().status.lock().unwrap().phase;
                    let result = match phase {
                        Phase::Disconnected => vpn::connect(app.clone(), None).await,
                        Phase::Connected | Phase::Connecting => vpn::disconnect(app.clone()).await,
                        Phase::Disconnecting => return,
                    };
                    if let Err(e) = result {
                        vpn::notify(&app, "CyberGhost VPN", &e);
                    }
                });
            }
            "quit" => crate::request_quit(app),
            _ => {}
        })
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = event {
                toggle_main_window(tray.app_handle());
            }
        });
    if let Some(icon) = icon_for(Phase::Disconnected, false) {
        builder = builder.icon(icon);
    }
    let tray = builder.build(app)?;

    let state = app.state::<AppState>();
    *state.tray.lock().unwrap() = Some(TrayHandles { tray, status, toggle, last_key: String::new() });
    refresh(app);
    Ok(())
}

pub fn refresh(app: &AppHandle) {
    let state = app.state::<AppState>();
    let (phase, blocked, label, selected) = {
        let st = state.status.lock().unwrap();
        let label = st
            .target
            .as_ref()
            .map(|t| t.label())
            .or_else(|| st.server.clone())
            .unwrap_or_else(|| "VPN server".into());
        let selected = state
            .settings
            .lock()
            .unwrap()
            .selected_target
            .as_ref()
            .map(|t| t.label())
            .unwrap_or_else(|| "Best location".into());
        (st.phase, st.blocked, label, selected)
    };

    let (status_text, toggle_text, toggle_enabled) = match phase {
        Phase::Connected => (format!("Connected to {label}"), "Disconnect".to_string(), true),
        Phase::Connecting => (format!("Connecting to {label}…"), "Cancel".to_string(), true),
        Phase::Disconnecting => ("Disconnecting…".to_string(), "Disconnect".to_string(), false),
        Phase::Disconnected if blocked => (
            "Not connected - internet blocked by the kill switch".to_string(),
            format!("Connect to {selected}"),
            true,
        ),
        Phase::Disconnected => ("Not connected".to_string(), format!("Connect to {selected}"), true),
    };

    let key = format!("{phase:?}|{blocked}|{status_text}|{toggle_text}");
    let mut guard = state.tray.lock().unwrap();
    let Some(handles) = guard.as_mut() else { return };
    if handles.last_key == key {
        return;
    }
    let icon_changed = !handles.last_key.starts_with(&format!("{phase:?}|{blocked}|"));
    handles.last_key = key;
    let _ = handles.status.set_text(&status_text);
    let _ = handles.toggle.set_text(&toggle_text);
    let _ = handles.toggle.set_enabled(toggle_enabled);
    let _ = handles.tray.set_tooltip(Some(format!("CyberGhost VPN - {status_text}")));
    if icon_changed {
        let _ = handles.tray.set_icon(icon_for(phase, blocked));
    }
}
