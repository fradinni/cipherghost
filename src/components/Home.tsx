import { useCallback, useEffect, useRef, useState, type KeyboardEvent as ReactKeyboardEvent, type RefObject } from "react";
import { on } from "../lib/api";
import { useStatus, useStore } from "../lib/store";
import { formatBytes, formatDuration, formatRate, protocolLabel, sameTarget, targetKey, targetLabel, targetSubtitle, targetTitle } from "../lib/format";
import type { ConnectTarget, VpnStatus } from "../lib/types";
import type { SettingsSection } from "./Settings";
import { Banner, Flag, Spinner, Toggle } from "./Common";
import { Ghost, Icon } from "./Icons";

export const BEST: ConnectTarget = { kind: "best", serverType: "traffic" };

/** Saved locations without a country (left by older versions) cannot be connected to. */
const usable = (t: ConnectTarget) => t.kind === "best" || !!t.countryCode;

type CardState = "off" | "connecting" | "on" | "disconnecting" | "blocked";

function cardState(status: VpnStatus | null): CardState {
  if (!status) return "off";
  if (status.phase === "connected") return "on";
  if (status.phase === "connecting") return "connecting";
  if (status.phase === "disconnecting") return "disconnecting";
  return status.blocked ? "blocked" : "off";
}

export function TargetBadge({ target, size = 24 }: { target?: ConnectTarget | null; size?: number }) {
  if (!target || target.kind === "best" || !target.countryCode) {
    return (
      <span className="best-badge" style={{ width: size, height: size }}>
        <Icon.Sparkle size={size * 0.62} />
      </span>
    );
  }
  return <Flag code={target.countryCode} size={size} />;
}

function Orb({ state }: { state: CardState }) {
  return (
    <div className={`orb ${state}`} aria-hidden="true">
      <span className="orb-ring r1" />
      <span className="orb-ring r2" />
      <Ghost size={44} tone={state === "on" ? "brand" : "muted"} />
    </div>
  );
}

function MenuRow({ t, active, onPick }: { t: ConnectTarget; active: boolean; onPick: (t: ConnectTarget) => void }) {
  const subtitle = targetSubtitle(t);
  return (
    <button role="menuitemradio" aria-checked={active} tabIndex={-1} className={`menu-row ${active ? "active" : ""}`} onClick={() => onPick(t)}>
      <TargetBadge target={t} size={22} />
      <span className="menu-text">
        <span>{targetTitle(t)}</span>
        {subtitle && <small>{subtitle}</small>}
      </span>
      {active && <Icon.Check size={16} className="menu-check" />}
    </button>
  );
}

function LocationMenu({
  current,
  containerRef,
  onPick,
  onBrowse,
  onClose,
}: {
  current?: ConnectTarget | null;
  containerRef: RefObject<HTMLDivElement | null>;
  onPick: (t: ConnectTarget) => void;
  onBrowse: () => void;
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

  const favorites = (settings?.favorites ?? []).filter(usable);
  const recents = (settings?.recents ?? []).filter((r) => usable(r) && !favorites.some((f) => sameTarget(f, r))).slice(0, 4);

  return (
    <div className="menu" ref={ref} role="menu" aria-label="Choose a location" onKeyDown={onKeyDown}>
      <MenuRow t={BEST} active={sameTarget(BEST, current)} onPick={onPick} />
      {favorites.length > 0 && (
        <div role="group" aria-label="Favorites">
          <div className="menu-section" aria-hidden="true">
            Favorites
          </div>
          {favorites.map((t) => (
            <MenuRow key={targetKey(t)} t={t} active={sameTarget(t, current)} onPick={onPick} />
          ))}
        </div>
      )}
      {recents.length > 0 && (
        <div role="group" aria-label="Recent">
          <div className="menu-section" aria-hidden="true">
            Recent
          </div>
          {recents.map((t) => (
            <MenuRow key={targetKey(t)} t={t} active={sameTarget(t, current)} onPick={onPick} />
          ))}
        </div>
      )}
      <button role="menuitem" tabIndex={-1} className="menu-row more" onClick={onBrowse}>
        <Icon.Globe size={18} />
        <span>Browse all locations</span>
      </button>
    </div>
  );
}

function StatusCard({ onBrowse }: { onBrowse: () => void }) {
  const store = useStore();
  const status = useStatus();
  const { settings } = store;
  const [menuOpen, setMenuOpen] = useState(false);
  const [dismissedError, setDismissedError] = useState<string | null>(null);
  const [blockedBusy, setBlockedBusy] = useState<"reconnect" | "unblock" | null>(null);
  const [copied, setCopied] = useState(false);
  const [, setTick] = useState(0);
  const wrapRef = useRef<HTMLDivElement>(null);
  const buttonRef = useRef<HTMLButtonElement>(null);

  const phase = status?.phase ?? "disconnected";
  const state = cardState(status);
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

  const closeMenu = useCallback((restoreFocus: boolean) => {
    setMenuOpen(false);
    if (restoreFocus) buttonRef.current?.focus();
  }, []);

  const connected = phase === "connected";
  const busy = phase === "connecting" || phase === "disconnecting";
  const shown = connected || phase === "connecting" ? status?.target ?? settings?.selectedTarget : settings?.selectedTarget;
  const ip = status?.publicIp;
  const duration = status?.connectedSince ? Date.now() - status.connectedSince : 0;

  const title = { off: "Not protected", connecting: "Connecting…", on: "Protected", disconnecting: "Disconnecting…", blocked: "Traffic blocked" }[state];
  const subtitle = {
    off: "Your IP address and traffic are visible to your network.",
    connecting: `${status?.progress || "Connecting"}…`,
    on: `${protocolLabel(status?.protocol)} tunnel · ${formatDuration(duration)}`,
    disconnecting: "Closing the tunnel…",
    blocked: "The VPN dropped. The kill switch keeps you offline until you reconnect.",
  }[state];

  const lastError = status?.lastError && status.lastError !== dismissedError ? status.lastError : null;
  const error = phase === "disconnected" && !status?.blocked ? lastError : null;
  // While connected the backend uses lastError for warnings (e.g. a kill switch in reduced mode).
  const warning = connected ? lastError : null;

  const pick = async (t: ConnectTarget) => {
    closeMenu(true);
    if (connected) await store.selectAndConnect(t);
    else await store.select(t);
  };

  const blockedAction = async (which: "reconnect" | "unblock") => {
    setBlockedBusy(which);
    try {
      if (which === "reconnect") await store.connect(status?.target ?? settings?.lastTarget ?? null);
      else await store.unblock();
    } finally {
      setBlockedBusy(null);
    }
  };

  const copyIp = async () => {
    if (!ip?.ip || !navigator.clipboard) return;
    await navigator.clipboard.writeText(ip.ip).catch(() => undefined);
    setCopied(true);
    window.setTimeout(() => setCopied(false), 1500);
  };

  const location = (
    <div
      className="sc-location"
      ref={wrapRef}
      onBlur={(e) => {
        if (menuOpen && e.relatedTarget && !e.currentTarget.contains(e.relatedTarget as Node)) closeMenu(false);
      }}
    >
      <button
        ref={buttonRef}
        className="sc-location-btn"
        onClick={() => setMenuOpen((o) => !o)}
        disabled={busy}
        aria-haspopup="menu"
        aria-expanded={menuOpen}
      >
        <TargetBadge target={shown} size={30} />
        <span className="sc-location-text">
          <small>{connected ? "Connected to" : phase === "connecting" ? "Connecting to" : "Location"}</small>
          <strong>{targetLabel(shown)}</strong>
        </span>
        <span className="sc-change">
          Change <Icon.Chevron dir={menuOpen ? "up" : "down"} size={14} />
        </span>
      </button>
      {menuOpen && (
        <LocationMenu
          current={settings?.selectedTarget ?? BEST}
          containerRef={wrapRef}
          onPick={pick}
          onBrowse={() => {
            setMenuOpen(false);
            onBrowse();
          }}
          onClose={closeMenu}
        />
      )}
    </div>
  );

  return (
    <section className={`card status-card ${state}`} aria-label="Connection">
      <div className="sc-head">
        <Orb state={state} />
        <div className="sc-head-text">
          <h1 aria-live="polite">{title}</h1>
          <p>{subtitle}</p>
        </div>
      </div>

      {error && (
        <Banner kind="error" onClose={() => setDismissedError(error)}>
          {error}
        </Banner>
      )}
      {warning && (
        <Banner kind="warn" onClose={() => setDismissedError(warning)}>
          {warning}
        </Banner>
      )}

      {location}

      {state === "blocked" ? (
        <div className="sc-actions">
          <button className="btn big primary" onClick={() => blockedAction("reconnect")} disabled={!!blockedBusy}>
            {blockedBusy === "reconnect" ? <Spinner size={16} /> : <Icon.Power size={18} />} Reconnect
          </button>
          <button className="btn big outline" onClick={() => blockedAction("unblock")} disabled={!!blockedBusy}>
            {blockedBusy === "unblock" ? <Spinner size={16} /> : <Icon.Unlock size={18} />} Unblock
          </button>
        </div>
      ) : (
        <button
          className={`btn big ${state === "off" ? "primary" : "outline"}`}
          onClick={store.toggleConnection}
          disabled={phase === "disconnecting"}
          aria-keyshortcuts="Control+Enter"
          title="Ctrl+Enter"
        >
          {busy ? <Spinner size={16} /> : <Icon.Power size={18} />}
          {state === "off" ? "Connect" : state === "connecting" ? "Cancel" : state === "on" ? "Disconnect" : "Disconnecting"}
        </button>
      )}

      <div className={`sc-ip ${connected ? "safe" : "exposed"}`}>
        {connected ? <Icon.Lock size={14} /> : <Icon.Unlock size={14} />}
        <span className="muted">{connected ? "VPN IP" : "Visible IP"}</span>
        <strong>{status?.blocked && !connected ? "blocked" : ip?.ip ?? "…"}</strong>
        {ip?.city && !(status?.blocked && !connected) && <span className="muted">· {ip.city}</span>}
        {ip?.ip && !(status?.blocked && !connected) && (
          <button className="icon-btn tiny" onClick={copyIp} aria-label="Copy the IP address" title={copied ? "Copied" : "Copy"}>
            {copied ? <Icon.Check size={13} /> : <Icon.Copy size={13} />}
          </button>
        )}
      </div>
    </section>
  );
}

const SAMPLES = 60;

function Sparkline({ rx, tx }: { rx: number[]; tx: number[] }) {
  const max = Math.max(1, ...rx, ...tx);
  const pts = (list: number[]) =>
    list.map((v, i) => `${((i + SAMPLES - list.length) / (SAMPLES - 1)) * 300},${60 - (v / max) * 54}`).join(" ");
  const rxPts = pts(rx);
  const first = ((SAMPLES - rx.length) / (SAMPLES - 1)) * 300;
  return (
    <svg className="sparkline" viewBox="0 0 300 62" preserveAspectRatio="none" aria-hidden="true">
      {rx.length > 1 && <polygon className="spark-area" points={`${first},62 ${rxPts} 300,62`} />}
      {rx.length > 1 && <polyline className="spark-rx" points={rxPts} />}
      {tx.length > 1 && <polyline className="spark-tx" points={pts(tx)} />}
    </svg>
  );
}

function TrafficCard({ status }: { status: VpnStatus }) {
  const { settings } = useStore();
  const [hist, setHist] = useState<{ since: number | null | undefined; seq: number; rx: number[]; tx: number[] }>({
    since: status.connectedSince,
    seq: -1,
    rx: [],
    tx: [],
  });
  if (hist.since !== status.connectedSince) {
    setHist({ since: status.connectedSince, seq: status.seq, rx: [status.rxRate], tx: [status.txRate] });
  } else if (hist.seq !== status.seq) {
    setHist({ ...hist, seq: status.seq, rx: [...hist.rx, status.rxRate].slice(-SAMPLES), tx: [...hist.tx, status.txRate].slice(-SAMPLES) });
  }
  const transport = status.protocol === "openvpn" ? (settings?.transport ?? "udp").toUpperCase() : "UDP";
  return (
    <section className="card traffic-card" aria-label="Traffic">
      <div className="card-title">
        <span>Traffic</span>
        <span className="card-meta">last minute</span>
      </div>
      <Sparkline rx={hist.rx} tx={hist.tx} />
      <div className="traffic-stats">
        <div className="tstat rx">
          <Icon.ArrowDown size={16} />
          <div>
            <strong>{formatRate(status.rxRate)}</strong>
            <small>{formatBytes(status.rxBytes)} received</small>
          </div>
        </div>
        <div className="tstat tx">
          <Icon.ArrowUp size={16} />
          <div>
            <strong>{formatRate(status.txRate)}</strong>
            <small>{formatBytes(status.txBytes)} sent</small>
          </div>
        </div>
      </div>
      <div className="chips small">
        <span className="chip static">{protocolLabel(status.protocol)}</span>
        <span className="chip static">{transport}</span>
        {status.server && <span className="chip static mono">{status.server}</span>}
        {status.iface && <span className="chip static mono">{status.iface}</span>}
      </div>
    </section>
  );
}

function QuickConnect({ onBrowse }: { onBrowse: () => void }) {
  const store = useStore();
  const status = useStatus();
  const favorites = (store.settings?.favorites ?? []).filter(usable);
  const recents = (store.settings?.recents ?? []).filter((r) => usable(r) && !favorites.some((f) => sameTarget(f, r))).slice(0, 3);
  const busy = status?.phase === "connecting" || status?.phase === "disconnecting";
  const current = status?.phase === "connected" ? store.settings?.selectedTarget ?? BEST : null;
  const chip = (t: ConnectTarget, kind: "best" | "fav" | "recent") => {
    const active = !!current && sameTarget(t, current);
    return (
      <button
        key={`${kind}-${targetKey(t)}`}
        className={`chip ${active ? "active" : ""}`}
        disabled={busy || active}
        onClick={() => store.selectAndConnect(t)}
        title={active ? "Connected" : `Connect to ${targetLabel(t)}`}
      >
        <TargetBadge target={t} size={18} />
        <span>{targetTitle(t)}</span>
        {t.serverType === "torrent" && <small className="chip-tag">P2P</small>}
        {kind === "fav" && <Icon.Star size={12} filled className="chip-star" />}
      </button>
    );
  };
  return (
    <section className="card quick-card" aria-label="Quick connect">
      <div className="card-title">
        <span>Quick connect</span>
        <button className="card-link" onClick={onBrowse}>
          All locations <Icon.Chevron size={13} />
        </button>
      </div>
      <div className="chips">
        {chip(BEST, "best")}
        {favorites.map((t) => chip(t, "fav"))}
        {recents.map((t) => chip(t, "recent"))}
      </div>
    </section>
  );
}

function ProtectionCard({ onOpenSettings }: { onOpenSettings: (s: SettingsSection) => void }) {
  const store = useStore();
  const status = useStatus();
  const s = store.settings!;
  const nft = store.env?.nft ?? true;
  const pendingChange = status?.phase === "connected" && status.killswitch !== s.killSwitch;
  return (
    <section className="card protect-card" aria-label="Protection">
      <div className="card-title">
        <span>Protection</span>
        <button className="card-link" onClick={() => onOpenSettings("privacy")}>
          Privacy settings <Icon.Chevron size={13} />
        </button>
      </div>
      <div className="prot-row">
        <Icon.Shield size={18} />
        <div className="prot-text">
          <span>Kill switch</span>
          <small>{pendingChange ? "Applies on the next connection" : !nft ? "nftables is not installed" : "Blocks all traffic if the VPN drops"}</small>
        </div>
        <Toggle checked={s.killSwitch} onChange={(v) => store.updateSettings({ killSwitch: v })} disabled={!nft} label="Kill switch" />
      </div>
      <div className="prot-row">
        <Icon.Devices size={18} />
        <div className="prot-text">
          <span>Local network access</span>
          <small>Printers and NAS stay reachable</small>
        </div>
        <Toggle checked={s.allowLan} onChange={(v) => store.updateSettings({ allowLan: v })} disabled={!s.killSwitch} label="Local network access" />
      </div>
      <div className="prot-row">
        <Icon.Dns size={18} />
        <div className="prot-text">
          <span>DNS leak protection</span>
          <small>DNS requests stay inside the tunnel</small>
        </div>
        <span className="always-on">
          <Icon.Check size={14} /> Always
        </span>
      </div>
      <div className="prot-row">
        <Icon.Network size={18} />
        <div className="prot-text">
          <span>IPv6 leak protection</span>
          <small>IPv6 is off while connected</small>
        </div>
        <span className="always-on">
          <Icon.Check size={14} /> Always
        </span>
      </div>
    </section>
  );
}

export function Home({ onBrowse, onOpenSettings }: { onBrowse: () => void; onOpenSettings: (s: SettingsSection) => void }) {
  const status = useStatus();
  return (
    <div className="home">
      <StatusCard onBrowse={onBrowse} />
      {status?.phase === "connected" && <TrafficCard status={status} />}
      <QuickConnect onBrowse={onBrowse} />
      <ProtectionCard onOpenSettings={onOpenSettings} />
    </div>
  );
}
