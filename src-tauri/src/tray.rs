//! System tray icon and menu.

use crate::models::Phase;
use crate::vpn::{self, AppState};
use std::sync::atomic::Ordering;
use tauri::image::Image;
use tauri::menu::{Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Emitter, Manager, Wry};

/// Position of "Unblock internet" (after status, separator, show, toggle).
const UNBLOCK_POSITION: usize = 4;

/// Only used on the main thread.
pub struct TrayHandles {
    tray: TrayIcon<Wry>,
    menu: Menu<Wry>,
    status: MenuItem<Wry>,
    toggle: MenuItem<Wry>,
    unblock: MenuItem<Wry>,
    applied: Option<View>,
}

#[derive(Clone, PartialEq)]
struct View {
    phase: Phase,
    blocked: bool,
    status_text: String,
    toggle_text: String,
    toggle_enabled: bool,
}

impl View {
    fn key(&self) -> String {
        format!("{:?}|{}|{}|{}|{}", self.phase, self.blocked, self.status_text, self.toggle_text, self.toggle_enabled)
    }

    fn show_unblock(&self) -> bool {
        self.blocked && self.phase == Phase::Disconnected
    }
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

fn run_action(app: &AppHandle, action: &'static str) {
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        let phase = app.state::<AppState>().status.lock().unwrap().phase;
        let result = match (action, phase) {
            ("unblock", _) => vpn::unblock(app.clone()).await,
            (_, Phase::Disconnected) => vpn::connect(app.clone(), None).await,
            (_, Phase::Connected | Phase::Connecting) => vpn::disconnect(app.clone()).await,
            (_, Phase::Disconnecting) => return,
        };
        if let Err(e) = result {
            vpn::notify(&app, "CyberGhost VPN", &e);
        }
    });
}

pub fn create(app: &AppHandle) -> tauri::Result<()> {
    let status = MenuItem::with_id(app, "status", "Not connected", false, None::<&str>)?;
    let show = MenuItem::with_id(app, "show", "Show CyberGhost VPN", true, None::<&str>)?;
    let toggle = MenuItem::with_id(app, "toggle", "Connect to Best location", true, None::<&str>)?;
    let unblock = MenuItem::with_id(app, "unblock", "Unblock internet", true, None::<&str>)?;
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
        .tooltip("CyberGhost VPN")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| match event.id.as_ref() {
            "show" => show_main_window(app),
            "settings" => {
                show_main_window(app);
                let _ = app.emit("open-settings", ());
            }
            "toggle" => run_action(app, "toggle"),
            "unblock" => run_action(app, "unblock"),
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
    *state.tray.lock().unwrap() = Some(TrayHandles { tray, menu, status, toggle, unblock, applied: None });
    state.tray_available.store(true, Ordering::SeqCst);
    refresh(app);
    Ok(())
}

fn current_view(state: &AppState) -> View {
    let (phase, blocked, label) = {
        let st = state.status.lock().unwrap();
        let label = st
            .target
            .as_ref()
            .map(|t| t.label())
            .or_else(|| st.server.clone())
            .unwrap_or_else(|| "VPN server".into());
        (st.phase, st.blocked, label)
    };
    let selected = state
        .settings
        .lock()
        .unwrap()
        .selected_target
        .as_ref()
        .map(|t| t.label())
        .unwrap_or_else(|| "Best location".into());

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
    View { phase, blocked, status_text, toggle_text, toggle_enabled }
}

/// Updates the tray from any thread. Tray and menu calls block on the main
/// thread, so the work is queued there (it runs inline on the main thread).
pub fn refresh(app: &AppHandle) {
    let state = app.state::<AppState>();
    if !state.tray_available.load(Ordering::SeqCst) {
        return;
    }
    let key = current_view(&state).key();
    {
        let mut queued = state.tray_key.lock().unwrap();
        if *queued == key {
            return;
        }
        *queued = key;
    }
    let handle = app.clone();
    let _ = app.run_on_main_thread(move || refresh_on_main(&handle));
}

fn refresh_on_main(app: &AppHandle) {
    let state = app.state::<AppState>();
    let view = current_view(&state);
    let (tray, menu, status, toggle, unblock, previous) = {
        let mut guard = state.tray.lock().unwrap();
        let Some(h) = guard.as_mut() else { return };
        if h.applied.as_ref() == Some(&view) {
            return;
        }
        let previous = h.applied.replace(view.clone());
        (h.tray.clone(), h.menu.clone(), h.status.clone(), h.toggle.clone(), h.unblock.clone(), previous)
    };
    let _ = status.set_text(&view.status_text);
    let _ = toggle.set_text(&view.toggle_text);
    let _ = toggle.set_enabled(view.toggle_enabled);
    let icon_changed = previous.as_ref().is_none_or(|p| p.phase != view.phase || p.blocked != view.blocked);
    if icon_changed {
        let _ = tray.set_icon(icon_for(view.phase, view.blocked));
    }
    let was_shown = previous.as_ref().is_some_and(View::show_unblock);
    if view.show_unblock() && !was_shown {
        let _ = menu.insert(&unblock, UNBLOCK_POSITION);
    } else if !view.show_unblock() && was_shown {
        let _ = menu.remove(&unblock);
    }
}
