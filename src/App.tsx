import { useCallback, useEffect, useState, type ReactNode } from "react";
import { createPortal } from "react-dom";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { api, errorText, on } from "./lib/api";
import { useStatus, useStore } from "./lib/store";
import { ConnectionPanel } from "./components/ConnectionPanel";
import { ServerBrowser, type Category } from "./components/ServerBrowser";
import { SettingsView, type SettingsSection } from "./components/Settings";
import { LoginScreen, SetupScreen } from "./components/Setup";
import { Banner, Modal, Spinner } from "./components/Common";
import { Ghost, Icon } from "./components/Icons";

function TitleBar() {
  const win = getCurrentWindow();
  return (
    <div className="titlebar" data-tauri-drag-region>
      <div className="titlebar-brand" data-tauri-drag-region>
        <Ghost size={16} />
        <span data-tauri-drag-region>CyberGhost VPN</span>
      </div>
      <div className="titlebar-actions">
        <button onClick={() => win.minimize().catch(() => undefined)} aria-label="Minimize" title="Minimize">
          <Icon.Minimize size={14} />
        </button>
        <button className="close" onClick={() => win.close().catch(() => undefined)} aria-label="Close" title="Close">
          <Icon.Close size={14} />
        </button>
      </div>
    </div>
  );
}

type View = "home" | "settings";

function Rail({
  view,
  section,
  expanded,
  category,
  onHome,
  onServers,
  onFavorites,
  onSettings,
}: {
  view: View;
  section: SettingsSection;
  expanded: boolean;
  category: Category;
  onHome: () => void;
  onServers: () => void;
  onFavorites: () => void;
  onSettings: (s: SettingsSection) => void;
}) {
  const connected = useStatus()?.phase === "connected";
  const item = (active: boolean, label: string, onClick: () => void, icon: ReactNode) => (
    <button className={`rail-item ${active ? "active" : ""}`} onClick={onClick} title={label} aria-label={label} aria-current={active ? "page" : undefined}>
      {icon}
    </button>
  );
  return (
    <nav className="rail">
      {item(view === "home" && !expanded, "CyberGhost VPN", onHome, (
        <span className={`rail-ghost ${connected ? "on" : ""}`}>
          <Ghost size={22} body={connected ? "#FFCC00" : "#B3B7D6"} eyes="#1C1E30" />
        </span>
      ))}
      {item(view === "home" && expanded && category !== "favorites", "All servers", onServers, <Icon.Globe size={20} />)}
      {item(view === "home" && expanded && category === "favorites", "Favorites", onFavorites, <Icon.Star size={20} />)}
      {item(view === "settings" && section === "privacy", "Privacy settings", () => onSettings("privacy"), <Icon.Shield size={20} />)}
      <div className="rail-spacer" />
      {item(view === "settings" && section === "account", "My Account", () => onSettings("account"), <Icon.User size={20} />)}
      {item(view === "settings" && section !== "account" && section !== "privacy", "Settings", () => onSettings("general"), <Icon.Gear size={20} />)}
    </nav>
  );
}

function MainScreen() {
  const store = useStore();
  const { setToast } = store;
  const settings = store.settings!;
  const [view, setView] = useState<View>("home");
  const [section, setSection] = useState<SettingsSection>("general");
  const [category, setCategory] = useState<Category>("all");
  const [expanded, setExpanded] = useState<boolean>(settings.expanded);

  const setMode = useCallback(
    (value: boolean) => {
      setExpanded(value);
      api.setWindowMode(value).catch((e) => setToast(errorText(e)));
    },
    [setToast],
  );

  // The window starts compact before login; restore the saved layout.
  useEffect(() => {
    api.setWindowMode(expanded).catch((e) => setToast(errorText(e)));
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  useEffect(() => {
    const sub = on("open-settings", () => {
      setView("settings");
      setSection("general");
    });
    return () => {
      sub.then((u) => u());
    };
  }, []);

  const openBrowser = (c: Category = "all") => {
    setView("home");
    setCategory(c);
    if (!expanded) setMode(true);
  };
  const openSettings = useCallback((s: SettingsSection) => {
    setSection(s);
    setView("settings");
  }, []);

  return (
    <div className="shell">
      <Rail
        view={view}
        section={section}
        expanded={expanded}
        category={category}
        onHome={() => {
          setView("home");
          if (expanded) setMode(false);
        }}
        onServers={() => openBrowser("all")}
        onFavorites={() => openBrowser("favorites")}
        onSettings={openSettings}
      />
      {view === "settings" ? (
        <SettingsView section={section} onSection={setSection} wide={expanded} />
      ) : (
        <>
          <ConnectionPanel
            expanded={expanded}
            onToggleExpand={() => setMode(!expanded)}
            onOpenBrowser={() => openBrowser("all")}
            onOpenSettings={openSettings}
          />
          {expanded && <ServerBrowser category={category} onCategory={setCategory} onOpenSettings={openSettings} />}
        </>
      )}
    </div>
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
          <button className="btn ghost" onClick={onCancel} disabled={!!quitting}>
            Cancel
          </button>
          <button className="btn ghost" onClick={() => quit(false)} disabled={!!quitting}>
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

export default function App() {
  const store = useStore();
  const { toast, setToast } = store;
  const [skipSetup, setSkipSetup] = useState(false);
  const [quitAsk, setQuitAsk] = useState(false);
  const theme = store.settings?.theme ?? "dark";
  const systemTitlebar = store.settings?.systemTitlebar ?? false;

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

  let content;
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
        <Ghost size={72} body="#B3B7D6" />
        <p>CyberGhost VPN could not start: {store.bootError}</p>
        <button className="btn primary" onClick={store.reload}>
          Retry
        </button>
      </div>
    );
  } else if (store.env.needsSetup && !skipSetup) {
    content = <SetupScreen onContinue={() => setSkipSetup(true)} />;
  } else if (!store.account?.loggedIn) {
    content = <LoginScreen onRunSetup={() => setSkipSetup(false)} />;
  } else {
    content = <MainScreen />;
  }

  return (
    <div className={`app theme-${theme}`}>
      {!systemTitlebar && <TitleBar />}
      <div className="app-body">{content}</div>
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
