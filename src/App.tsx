import { useCallback, useEffect, useState, type ReactNode } from "react";
import { createPortal } from "react-dom";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { api, errorText, on } from "./lib/api";
import { APP_NAME } from "./lib/brand";
import { useStatus, useStore } from "./lib/store";
import { Home } from "./components/Home";
import { Locations, type Tab } from "./components/Locations";
import { SettingsView, type SettingsSection } from "./components/Settings";
import { LoginScreen, SetupScreen } from "./components/Setup";
import { Banner, Modal, Spinner } from "./components/Common";
import { Ghost, Icon } from "./components/Icons";

function useMediaQuery(query: string): boolean {
  const [matches, setMatches] = useState(() => window.matchMedia(query).matches);
  useEffect(() => {
    const m = window.matchMedia(query);
    const onChange = () => setMatches(m.matches);
    onChange();
    m.addEventListener("change", onChange);
    return () => m.removeEventListener("change", onChange);
  }, [query]);
  return matches;
}

/** The app's header bar; the window controls are left out when the desktop draws its own title bar. */
function HeaderBar({ leading, title, trailing }: { leading?: ReactNode; title?: ReactNode; trailing?: ReactNode }) {
  const systemTitlebar = useStore().settings?.systemTitlebar ?? false;
  const win = getCurrentWindow();
  return (
    <header className="headerbar" data-tauri-drag-region>
      {leading}
      <div className="hb-title" data-tauri-drag-region>
        {title ?? (
          <>
            <Ghost size={20} />
            <span data-tauri-drag-region>{APP_NAME}</span>
          </>
        )}
      </div>
      <div className="hb-spacer" data-tauri-drag-region />
      {trailing}
      {!systemTitlebar && (
        <div className="hb-window">
          <button onClick={() => win.minimize().catch(() => undefined)} aria-label="Minimize" title="Minimize">
            <Icon.Minimize size={14} />
          </button>
          <button className="close" onClick={() => win.close().catch(() => undefined)} aria-label="Close" title="Close">
            <Icon.Close size={14} />
          </button>
        </div>
      )}
    </header>
  );
}

function StatusPill() {
  const status = useStatus();
  const phase = status?.phase ?? "disconnected";
  const state = phase === "connected" ? "on" : phase === "disconnected" ? (status?.blocked ? "blocked" : "off") : "busy";
  const label = { on: "Protected", off: "Not protected", blocked: "Blocked", busy: phase === "connecting" ? "Connecting" : "Disconnecting" }[state];
  return (
    <span className={`hb-status ${state}`} role="status">
      <span className="dot" /> {label}
    </span>
  );
}

type View = "home" | "settings";

function MainScreen() {
  const store = useStore();
  const { setToast, toggleConnection } = store;
  const wide = useMediaQuery("(min-width: 760px)");
  const [view, setView] = useState<View>("home");
  const [section, setSection] = useState<SettingsSection>("general");
  const [tab, setTab] = useState<Tab>("all");
  const [showLocations, setShowLocations] = useState(false);
  const [focusSearch, setFocusSearch] = useState(0);

  // Restore the size the window had last time (compact or wide); the layout follows the width.
  useEffect(() => {
    api.setWindowMode(store.settings?.expanded ?? false).catch((e) => setToast(errorText(e)));
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  const openSettings = useCallback((s: SettingsSection) => {
    setSection(s);
    setView("settings");
  }, []);

  const browse = useCallback(() => {
    setView("home");
    setShowLocations(true);
    setFocusSearch((n) => n + 1);
  }, []);

  useEffect(() => {
    const sub = on("open-settings", () => openSettings("general"));
    return () => {
      sub.then((u) => u());
    };
  }, [openSettings]);

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      const ctrl = e.ctrlKey || e.metaKey;
      if (ctrl && e.key.toLowerCase() === "f") {
        e.preventDefault();
        browse();
      } else if (ctrl && e.key === ",") {
        e.preventDefault();
        openSettings("general");
      } else if (ctrl && e.key === "Enter") {
        e.preventDefault();
        toggleConnection();
      } else if (e.key === "Escape" && !e.defaultPrevented && !document.querySelector(".modal, .menu")) {
        if (view === "settings") setView("home");
        else if (!wide && showLocations) setShowLocations(false);
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [browse, openSettings, toggleConnection, view, wide, showLocations]);

  const header =
    view === "settings" ? (
      <HeaderBar
        leading={
          <button className="hb-btn" onClick={() => setView("home")} aria-label="Back" title="Back (Esc)">
            <Icon.Back size={18} />
          </button>
        }
        title={<span className="hb-page">Settings</span>}
        trailing={<StatusPill />}
      />
    ) : (
      <HeaderBar
        trailing={
          <>
            {!wide && showLocations && <StatusPill />}
            <button className="hb-btn" onClick={() => openSettings("general")} aria-label="Settings" title="Settings (Ctrl+,)">
              <Icon.Gear size={18} />
            </button>
          </>
        }
      />
    );

  let body: ReactNode;
  if (view === "settings") body = <SettingsView section={section} onSection={setSection} wide={wide} />;
  else if (wide)
    body = (
      <div className="layout-two">
        <aside className="side">
          <Home onBrowse={browse} onOpenSettings={openSettings} />
        </aside>
        <Locations tab={tab} onTab={setTab} focusSearch={focusSearch} />
      </div>
    );
  else if (showLocations) body = <Locations tab={tab} onTab={setTab} onBack={() => setShowLocations(false)} focusSearch={focusSearch} />;
  else body = <Home onBrowse={browse} onOpenSettings={openSettings} />;

  return (
    <>
      {header}
      <div className="app-body">{body}</div>
    </>
  );
}

/** Shown when the tray (or the window manager) asks to quit while the VPN is up. */
function QuitDialog({ onCancel }: { onCancel: () => void }) {
  const [quitting, setQuitting] = useState<"stay" | "disconnect" | null>(null);
  const [error, setError] = useState<string | null>(null);
  // The backend exits on success; an answer means the VPN could not be stopped.
  const quit = async (disconnect: boolean) => {
    setQuitting(disconnect ? "disconnect" : "stay");
    setError(null);
    try {
      await api.quit(disconnect);
    } catch (e) {
      setError(errorText(e));
    }
    setQuitting(null);
  };
  return (
    <Modal
      title="You are still connected"
      onClose={quitting ? undefined : onCancel}
      actions={
        <>
          <button className="btn outline" onClick={onCancel} disabled={!!quitting}>
            Cancel
          </button>
          <button className="btn outline" onClick={() => quit(false)} disabled={!!quitting}>
            {quitting === "stay" && <Spinner size={14} />} Quit, stay connected
          </button>
          <button className="btn primary" onClick={() => quit(true)} disabled={!!quitting}>
            {quitting === "disconnect" ? (
              <>
                <Spinner size={14} /> Disconnecting…
              </>
            ) : (
              "Disconnect & quit"
            )}
          </button>
        </>
      }
    >
      The VPN connection keeps running in the background if you quit without disconnecting. You can disconnect it later from this app
      or with <code>sudo cyberghostvpn --stop</code>.
      {error && <Banner kind="error">{error}</Banner>}
    </Modal>
  );
}

function useEffectiveTheme(theme: "system" | "dark" | "light"): "dark" | "light" {
  const prefersDark = useMediaQuery("(prefers-color-scheme: dark)");
  return theme === "system" ? (prefersDark ? "dark" : "light") : theme;
}

export default function App() {
  const store = useStore();
  const { toast, setToast } = store;
  const [skipSetup, setSkipSetup] = useState(false);
  const [quitAsk, setQuitAsk] = useState(false);
  const theme = useEffectiveTheme(store.settings?.theme ?? "system");

  useEffect(() => {
    document.documentElement.dataset.theme = theme;
  }, [theme]);

  useEffect(() => {
    if (!toast) return;
    const id = window.setTimeout(() => setToast(null), 6000);
    return () => window.clearTimeout(id);
  }, [toast, setToast]);

  useEffect(() => {
    const sub = on("quit-requested", () => setQuitAsk(true));
    return () => {
      sub.then((u) => u());
    };
  }, []);

  let content: ReactNode;
  if (!store.ready) {
    content = (
      <div className="splash">
        <Ghost size={72} />
        <Spinner size={22} label="Loading" />
      </div>
    );
  } else if (store.bootError || !store.env || !store.settings) {
    content = (
      <div className="splash">
        <Ghost size={72} tone="muted" />
        <p>
          {APP_NAME} could not start: {store.bootError}
        </p>
        <button className="btn primary" onClick={store.reload}>
          Retry
        </button>
      </div>
    );
  } else if (store.env.needsSetup && !skipSetup) {
    content = <SetupScreen onContinue={() => setSkipSetup(true)} />;
  } else if (!store.account?.loggedIn) {
    content = <LoginScreen onRunSetup={() => setSkipSetup(false)} />;
  }

  return (
    <div className="app">
      {content ? (
        <>
          <HeaderBar />
          <div className="app-body">{content}</div>
        </>
      ) : (
        <MainScreen />
      )}
      {quitAsk && <QuitDialog onCancel={() => setQuitAsk(false)} />}
      {createPortal(
        <div className="toast-region" aria-live="polite">
          {toast && (
            <div className="toast">
              <span>{toast}</span>
              <button className="icon-btn small" onClick={() => setToast(null)} aria-label="Dismiss notification" title="Dismiss">
                <Icon.Close size={14} />
              </button>
            </div>
          )}
        </div>,
        document.body,
      )}
    </div>
  );
}
