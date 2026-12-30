import { useEffect, useMemo, useRef, useState } from "react";
import { useStore } from "../lib/store";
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

function LocationPicker({
  current,
  onPick,
  onMore,
  onClose,
}: {
  current?: ConnectTarget | null;
  onPick: (t: ConnectTarget) => void;
  onMore: () => void;
  onClose: () => void;
}) {
  const { settings } = useStore();
  const ref = useRef<HTMLDivElement>(null);
  useEffect(() => {
    const onDown = (e: MouseEvent) => {
      if (ref.current && !ref.current.contains(e.target as Node)) onClose();
    };
    const onKey = (e: KeyboardEvent) => e.key === "Escape" && onClose();
    document.addEventListener("mousedown", onDown);
    document.addEventListener("keydown", onKey);
    return () => {
      document.removeEventListener("mousedown", onDown);
      document.removeEventListener("keydown", onKey);
    };
  }, [onClose]);

  const favorites = settings?.favorites ?? [];
  const recents = (settings?.recents ?? []).filter((r) => !favorites.some((f) => sameTarget(f, r))).slice(0, 4);
  const best: ConnectTarget = { kind: "best", serverType: "traffic" };

  const Row = ({ t }: { t: ConnectTarget }) => (
    <button className={`picker-row ${sameTarget(t, current) ? "active" : ""}`} onClick={() => onPick(t)}>
      <TargetBadge target={t} size={24} />
      <span className="picker-text">
        <span>{targetTitle(t)}</span>
        {targetSubtitle(t) && <small>{targetSubtitle(t)}</small>}
      </span>
      {sameTarget(t, current) && <Icon.Check size={16} className="picker-check" />}
    </button>
  );

  return (
    <div className="picker" ref={ref} role="menu">
      <Row t={best} />
      {favorites.length > 0 && <div className="picker-section">Favorites</div>}
      {favorites.map((t) => (
        <Row key={targetKey(t)} t={t} />
      ))}
      {recents.length > 0 && <div className="picker-section">Recent</div>}
      {recents.map((t) => (
        <Row key={targetKey(t)} t={t} />
      ))}
      <button className="picker-row more" onClick={onMore}>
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
  onOpenSettings: (section: string) => void;
}) {
  const store = useStore();
  const { status, settings } = store;
  const [pickerOpen, setPickerOpen] = useState(false);
  const [dismissedError, setDismissedError] = useState<string | null>(null);
  const [, setTick] = useState(0);
  const tip = useMemo(() => randomTip(), []);

  const phase = status?.phase ?? "disconnected";
  useEffect(() => {
    if (phase !== "connected") return;
    const id = window.setInterval(() => setTick((t) => t + 1), 1000);
    return () => window.clearInterval(id);
  }, [phase]);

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
    setPickerOpen(false);
    if (connected) await store.selectAndConnect(t);
    else await store.select(t);
  };

  const error = status?.lastError && status.lastError !== dismissedError && phase === "disconnected" ? status.lastError : null;
  const duration = status?.connectedSince ? Date.now() - status.connectedSince : 0;

  return (
    <section className={`connection-panel ${phase}`}>
      <div className="panel-glow" />

      {status?.blocked && (
        <Banner
          kind="error"
          actions={
            <>
              <button className="btn small primary" onClick={() => store.connect(settings?.lastTarget ?? null)}>
                Reconnect
              </button>
              <button className="btn small ghost" onClick={store.unblock}>
                Unblock connection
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

      <header className="cp-header">
        <h1>CyberGhost VPN</h1>
        <p className={`cp-status ${phase} ${status?.blocked ? "blocked" : ""}`}>{subtitle}</p>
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
        <div className="pill-wrap">
          <button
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
              current={settings?.selectedTarget ?? { kind: "best", serverType: "traffic" }}
              onPick={pick}
              onMore={() => {
                setPickerOpen(false);
                onOpenBrowser();
              }}
              onClose={() => setPickerOpen(false)}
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
