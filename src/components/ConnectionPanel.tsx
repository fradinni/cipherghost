import { useCallback, useEffect, useMemo, useRef, useState, type KeyboardEvent as ReactKeyboardEvent, type RefObject } from "react";
import { on } from "../lib/api";
import { useStatus, useStore } from "../lib/store";
import {
  formatBytes,
  formatDuration,
  formatRate,
  protocolLabel,
  randomTip,
  sameTarget,
  targetKey,
  targetSubtitle,
  targetTitle,
} from "../lib/format";
import type { ConnectTarget } from "../lib/types";
import type { SettingsSection } from "./Settings";
import { Banner, Flag, Spinner } from "./Common";
import { Icon } from "./Icons";

function TargetBadge({ target, size = 24 }: { target?: ConnectTarget | null; size?: number }) {
  if (!target || target.kind === "best" || !target.countryCode) {
    return (
      <span className="best-badge" style={{ width: size, height: size }}>
        <Icon.Pin size={size * 0.72} />
        <Icon.Sparkle size={size * 0.45} className="best-sparkle" />
      </span>
    );
  }
  return <Flag code={target.countryCode} size={size} />;
}

function PowerRing({ phase, onClick, disabled }: { phase: string; onClick: () => void; disabled?: boolean }) {
  const label =
    phase === "connected" ? "Disconnect" : phase === "connecting" ? "Cancel connection" : phase === "disconnecting" ? "Disconnecting" : "Connect";
  return (
    <button className={`power-ring ${phase}`} onClick={onClick} disabled={disabled} aria-label={label} title={label}>
      <svg viewBox="0 0 160 160" className="power-ring-svg" aria-hidden="true">
        <circle className="ring-glow" cx="80" cy="80" r="70" />
        <circle className="ring-base" cx="80" cy="80" r="70" />
        <circle className="ring-arc" cx="80" cy="80" r="70" />
      </svg>
      <span className="power-glyph">
        <Icon.Power size={46} strokeWidth={2.2} />
      </span>
    </button>
  );
}

function PickerRow({ t, active, onPick }: { t: ConnectTarget; active: boolean; onPick: (t: ConnectTarget) => void }) {
  const subtitle = targetSubtitle(t);
  return (
    <button role="menuitemradio" aria-checked={active} tabIndex={-1} className={`picker-row ${active ? "active" : ""}`} onClick={() => onPick(t)}>
      <TargetBadge target={t} size={24} />
      <span className="picker-text">
        <span>{targetTitle(t)}</span>
        {subtitle && <small>{subtitle}</small>}
      </span>
      {active && <Icon.Check size={16} className="picker-check" />}
    </button>
  );
}

const BEST: ConnectTarget = { kind: "best", serverType: "traffic" };

function LocationPicker({
  current,
  containerRef,
  onPick,
  onMore,
  onClose,
}: {
  current?: ConnectTarget | null;
  /** The pill and the menu: a mouse press outside of it closes the menu. */
  containerRef: RefObject<HTMLDivElement | null>;
  onPick: (t: ConnectTarget) => void;
  onMore: () => void;
  onClose: (restoreFocus: boolean) => void;
}) {
  const { settings } = useStore();
  const ref = useRef<HTMLDivElement>(null);

  useEffect(() => {
    const onDown = (e: MouseEvent) => {
      if (!containerRef.current?.contains(e.target as Node)) onClose(false);
    };
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        e.preventDefault();
        onClose(true);
      }
    };
    document.addEventListener("mousedown", onDown);
    document.addEventListener("keydown", onKey);
    return () => {
      document.removeEventListener("mousedown", onDown);
      document.removeEventListener("keydown", onKey);
    };
  }, [containerRef, onClose]);

  const items = () => Array.from(ref.current?.querySelectorAll<HTMLElement>('[role^="menuitem"]') ?? []);

  useEffect(() => {
    const all = items();
    (all.find((i) => i.getAttribute("aria-checked") === "true") ?? all[0])?.focus();
  }, []);

  const onKeyDown = (e: ReactKeyboardEvent) => {
    const all = items();
    const i = all.indexOf(document.activeElement as HTMLElement);
    const next =
      e.key === "ArrowDown" ? (i + 1) % all.length : e.key === "ArrowUp" ? (i - 1 + all.length) % all.length : e.key === "Home" ? 0 : e.key === "End" ? all.length - 1 : -1;
    if (next < 0) return;
    e.preventDefault();
    all[next]?.focus();
  };

  const favorites = settings?.favorites ?? [];
  const recents = (settings?.recents ?? []).filter((r) => !favorites.some((f) => sameTarget(f, r))).slice(0, 4);

  return (
    <div className="picker" ref={ref} role="menu" aria-label="Choose a location" onKeyDown={onKeyDown}>
      <PickerRow t={BEST} active={sameTarget(BEST, current)} onPick={onPick} />
      {favorites.length > 0 && (
        <div role="group" aria-label="Favorites">
          <div className="picker-section" aria-hidden="true">
            Favorites
          </div>
          {favorites.map((t) => (
            <PickerRow key={targetKey(t)} t={t} active={sameTarget(t, current)} onPick={onPick} />
          ))}
        </div>
      )}
      {recents.length > 0 && (
        <div role="group" aria-label="Recent">
          <div className="picker-section" aria-hidden="true">
            Recent
          </div>
          {recents.map((t) => (
            <PickerRow key={targetKey(t)} t={t} active={sameTarget(t, current)} onPick={onPick} />
          ))}
        </div>
      )}
      <button role="menuitem" tabIndex={-1} className="picker-row more" onClick={onMore}>
        <Icon.Chevron dir="left" size={16} />
        <span>More servers…</span>
      </button>
    </div>
  );
}

export function ConnectionPanel({
  expanded,
  onToggleExpand,
  onOpenBrowser,
  onOpenSettings,
}: {
  expanded: boolean;
  onToggleExpand: () => void;
  onOpenBrowser: () => void;
  onOpenSettings: (section: SettingsSection) => void;
}) {
  const store = useStore();
  const status = useStatus();
  const { settings } = store;
  const [pickerOpen, setPickerOpen] = useState(false);
  const [dismissedError, setDismissedError] = useState<string | null>(null);
  const [killSwitchBusy, setKillSwitchBusy] = useState<"reconnect" | "unblock" | null>(null);
  const [, setTick] = useState(0);
  const tip = useMemo(() => randomTip(), []);
  const wrapRef = useRef<HTMLDivElement>(null);
  const pillRef = useRef<HTMLButtonElement>(null);

  const phase = status?.phase ?? "disconnected";
  useEffect(() => {
    if (phase !== "connected") return;
    const id = window.setInterval(() => setTick((t) => t + 1), 1000);
    return () => window.clearInterval(id);
  }, [phase]);

  // A dismissed error stays hidden only until the next attempt or drop.
  const [prevPhase, setPrevPhase] = useState(phase);
  if (prevPhase !== phase) {
    setPrevPhase(phase);
    if (phase === "connecting") setDismissedError(null);
  }
  useEffect(() => {
    const sub = on("connection-lost", () => setDismissedError(null));
    return () => {
      sub.then((u) => u());
    };
  }, []);

  const closePicker = useCallback((restoreFocus: boolean) => {
    setPickerOpen(false);
    if (restoreFocus) pillRef.current?.focus();
  }, []);

  const connected = phase === "connected";
  const busy = phase === "connecting" || phase === "disconnecting";
  const shownTarget = connected || phase === "connecting" ? status?.target ?? settings?.selectedTarget : settings?.selectedTarget;
  const ip = status?.publicIp;

  const subtitle =
    phase === "connected"
      ? "Connected"
      : phase === "connecting"
        ? "Connecting…"
        : phase === "disconnecting"
          ? "Disconnecting…"
          : status?.blocked
            ? "Internet traffic blocked"
            : "Start a Connection";

  const pick = async (t: ConnectTarget) => {
    closePicker(true);
    if (connected) await store.selectAndConnect(t);
    else await store.select(t);
  };

  const killSwitchAction = async (which: "reconnect" | "unblock") => {
    setKillSwitchBusy(which);
    try {
      if (which === "reconnect") await store.connect(status?.target ?? settings?.lastTarget ?? null);
      else await store.unblock();
    } finally {
      setKillSwitchBusy(null);
    }
  };

  const lastError = status?.lastError && status.lastError !== dismissedError ? status.lastError : null;
  const error = phase === "disconnected" ? lastError : null;
  // While connected the backend uses lastError for warnings (e.g. a kill switch in reduced mode).
  const warning = phase === "connected" ? lastError : null;
  const duration = status?.connectedSince ? Date.now() - status.connectedSince : 0;

  return (
    <section className={`connection-panel ${phase}`}>
      <div className="panel-glow" />

      {status?.blocked && (
        <Banner
          kind="error"
          actions={
            <>
              <button className="btn small primary" onClick={() => killSwitchAction("reconnect")} disabled={!!killSwitchBusy}>
                {killSwitchBusy === "reconnect" && <Spinner size={12} />} Reconnect
              </button>
              <button className="btn small ghost" onClick={() => killSwitchAction("unblock")} disabled={!!killSwitchBusy}>
                {killSwitchBusy === "unblock" && <Spinner size={12} />} Unblock connection
              </button>
            </>
          }
        >
          The VPN connection dropped. The kill switch is blocking internet traffic to keep your data safe.
        </Banner>
      )}
      {error && !status?.blocked && (
        <Banner kind="error" onClose={() => setDismissedError(error)}>
          {error}
        </Banner>
      )}
      {warning && (
        <Banner kind="warn" onClose={() => setDismissedError(warning)}>
          {warning}
        </Banner>
      )}

      <header className="cp-header">
        <h1>CyberGhost VPN</h1>
        <p className={`cp-status ${phase} ${status?.blocked ? "blocked" : ""}`} aria-live="polite">
          {subtitle}
        </p>
      </header>

      <div className="cp-ring">
        <PowerRing phase={phase} onClick={store.toggleConnection} disabled={phase === "disconnecting"} />
        <div className="cp-progress">
          {busy && (
            <>
              <Spinner size={14} /> <span>{status?.progress || (phase === "connecting" ? "Connecting" : "Disconnecting")}…</span>
            </>
          )}
          {connected && status?.server && <span className="cp-server">{status.server}</span>}
        </div>
        <button
          className={`expand-toggle ${expanded ? "expanded" : ""}`}
          onClick={onToggleExpand}
          aria-label={expanded ? "Hide server list" : "Show server list"}
          title={expanded ? "Hide server list" : "Show all servers"}
        >
          <Icon.Chevron dir={expanded ? "left" : "right"} size={18} />
        </button>
      </div>

      <div className="cp-location">
        <span className={`cp-label ${connected ? "connected" : ""}`}>{connected ? "Connected to:" : "Connect to:"}</span>
        <div
          className="pill-wrap"
          ref={wrapRef}
          onBlur={(e) => {
            if (pickerOpen && e.relatedTarget && !e.currentTarget.contains(e.relatedTarget as Node)) closePicker(false);
          }}
        >
          <button
            ref={pillRef}
            className="location-pill"
            onClick={() => setPickerOpen((o) => !o)}
            disabled={busy}
            aria-haspopup="menu"
            aria-expanded={pickerOpen}
          >
            <TargetBadge target={shownTarget} size={24} />
            <span className="pill-text">
              {shownTarget?.city && shownTarget.kind !== "server" && !shownTarget.service
                ? `${shownTarget.city}, ${shownTarget.countryName ?? shownTarget.countryCode}`
                : targetTitle(shownTarget)}
            </span>
            <Icon.Chevron dir={pickerOpen ? "up" : "down"} size={16} />
          </button>
          {pickerOpen && (
            <LocationPicker
              current={settings?.selectedTarget ?? BEST}
              containerRef={wrapRef}
              onPick={pick}
              onMore={() => {
                setPickerOpen(false);
                onOpenBrowser();
              }}
              onClose={closePicker}
            />
          )}
        </div>
        <div className={`cp-ip ${connected ? "safe" : "exposed"}`}>
          {connected ? (
            <>
              <span className="muted">VPN IP:</span> <strong>{ip?.ip ?? "…"}</strong>
            </>
          ) : (
            <>
              <span className="muted">Your IP:</span> <strong>{status?.blocked ? "blocked" : ip?.ip ?? "…"}</strong>
              {ip?.city && !status?.blocked && <span className="muted"> · {ip.city}</span>}
              <span className="exposed-tag">
                <Icon.Unlock size={12} /> Unprotected
              </span>
            </>
          )}
        </div>
      </div>

      {connected ? (
        <div className="stats-grid">
          <div className="stat">
            <Icon.ArrowDown size={18} />
            <div>
              <strong>{formatBytes(status?.rxBytes ?? 0)}</strong>
              <small>Downloaded</small>
              <span className="rate">{formatRate(status?.rxRate ?? 0)}</span>
            </div>
          </div>
          <div className="stat">
            <Icon.ArrowUp size={18} />
            <div>
              <strong>{formatBytes(status?.txBytes ?? 0)}</strong>
              <small>Uploaded</small>
              <span className="rate">{formatRate(status?.txRate ?? 0)}</span>
            </div>
          </div>
          <div className="stat">
            <Icon.Network size={18} />
            <div>
              <strong>{protocolLabel(status?.protocol)}</strong>
              <small>Protocol</small>
              <span className="rate">
                {status?.protocol === "openvpn" ? (settings?.transport ?? "udp").toUpperCase() : "UDP"}
                {status?.killswitch ? " · Kill switch on" : ""}
              </span>
            </div>
          </div>
          <div className="stat">
            <Icon.Clock size={18} />
            <div>
              <strong>{formatDuration(duration)}</strong>
              <small>Connected</small>
              <span className="rate">{status?.iface ?? ""}</span>
            </div>
          </div>
        </div>
      ) : (
        <div className="cp-tip">
          <strong>Did you know?</strong>
          <p>{tip}</p>
          {!settings?.killSwitch && (
            <button className="link" onClick={() => onOpenSettings("privacy")}>
              Privacy settings
            </button>
          )}
        </div>
      )}
    </section>
  );
}
