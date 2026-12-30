import { useContext, useEffect, useId, useMemo, useRef, useState, type KeyboardEvent, type ReactNode } from "react";
import { api, errorText, LINKS } from "../lib/api";
import { useStore } from "../lib/store";
import type { Settings } from "../lib/types";
import { Banner, FieldLabel, Modal, Spinner, Toggle } from "./Common";
import { Icon } from "./Icons";
import { SetupRunner } from "./Setup";
import { APP_NAME, APP_TAGLINE } from "../lib/brand";

export type SettingsSection = "general" | "vpn" | "privacy" | "rules" | "account" | "help";

const SECTIONS: { id: SettingsSection; label: string; icon: keyof typeof Icon }[] = [
  { id: "general", label: "General", icon: "Gear" },
  { id: "vpn", label: "Connection", icon: "Network" },
  { id: "privacy", label: "Privacy", icon: "Shield" },
  { id: "rules", label: "Automation", icon: "Wand" },
  { id: "account", label: "Account", icon: "User" },
  { id: "help", label: "About", icon: "Help" },
];

/** A setting with its title and description; the control inside is labelled by them. */
function Row({ title, description, children }: { title: string; description?: ReactNode; children: ReactNode }) {
  const id = useId();
  const hasDescription = !!description;
  const field = useMemo(
    () => ({ labelledBy: `${id}-title`, describedBy: hasDescription ? `${id}-desc` : undefined }),
    [id, hasDescription],
  );
  return (
    <div className="setting-row">
      <div className="setting-text">
        <span className="setting-title" id={field.labelledBy}>
          {title}
        </span>
        {description && (
          <span className="setting-desc" id={field.describedBy}>
            {description}
          </span>
        )}
      </div>
      <div className="setting-control">
        <FieldLabel.Provider value={field}>{children}</FieldLabel.Provider>
      </div>
    </div>
  );
}

function Segmented<T extends string>({
  value,
  options,
  onChange,
  disabled,
}: {
  value: T;
  options: { value: T; label: string }[];
  onChange: (v: T) => void;
  disabled?: boolean;
}) {
  const field = useContext(FieldLabel);
  const buttons = useRef<(HTMLButtonElement | null)[]>([]);
  const index = options.findIndex((o) => o.value === value);

  const onKeyDown = (e: KeyboardEvent) => {
    const n = options.length;
    const from = Math.max(index, 0);
    const next =
      e.key === "ArrowRight" || e.key === "ArrowDown"
        ? (from + 1) % n
        : e.key === "ArrowLeft" || e.key === "ArrowUp"
          ? (from - 1 + n) % n
          : e.key === "Home"
            ? 0
            : e.key === "End"
              ? n - 1
              : -1;
    const option = options[next];
    if (!option || disabled) return;
    e.preventDefault();
    buttons.current[next]?.focus();
    if (option.value !== value) onChange(option.value);
  };

  return (
    <div
      className={`segmented ${disabled ? "disabled" : ""}`}
      role="radiogroup"
      aria-labelledby={field.labelledBy}
      aria-describedby={field.describedBy}
      onKeyDown={onKeyDown}
    >
      {options.map((o, i) => (
        <button
          key={o.value}
          ref={(el) => {
            buttons.current[i] = el;
          }}
          role="radio"
          aria-checked={value === o.value}
          tabIndex={(index < 0 ? i === 0 : i === index) ? 0 : -1}
          className={value === o.value ? "active" : ""}
          onClick={() => !disabled && onChange(o.value)}
          disabled={disabled}
        >
          {o.label}
        </button>
      ))}
    </div>
  );
}

function Select<T extends string>({
  value,
  options,
  onChange,
  disabled,
}: {
  value: T;
  options: { value: T; label: string }[];
  onChange: (v: T) => void;
  disabled?: boolean;
}) {
  const field = useContext(FieldLabel);
  return (
    <select
      className="select"
      value={value}
      onChange={(e) => onChange(e.target.value as T)}
      disabled={disabled}
      aria-labelledby={field.labelledBy}
      aria-describedby={field.describedBy}
    >
      {options.map((o) => (
        <option key={o.value} value={o.value}>
          {o.label}
        </option>
      ))}
    </select>
  );
}

/** Whole seconds, committed on blur or Enter so the field can be cleared while typing. */
function SecondsInput({ value, onChange, disabled, max }: { value: number; onChange: (v: number) => void; disabled?: boolean; max: number }) {
  const field = useContext(FieldLabel);
  const unitId = useId();
  const [draft, setDraft] = useState<string | null>(null);
  const commit = () => {
    if (draft == null) return;
    const n = Math.trunc(Number(draft.trim() || "0"));
    const v = Number.isFinite(n) ? Math.max(0, Math.min(max, n)) : value;
    setDraft(null);
    if (v !== value) onChange(v);
  };
  return (
    <div className="number-input">
      <input
        type="number"
        inputMode="numeric"
        min={0}
        max={max}
        step={1}
        value={draft ?? String(value)}
        disabled={disabled}
        aria-labelledby={`${field.labelledBy ?? ""} ${unitId}`}
        aria-describedby={field.describedBy}
        onChange={(e) => setDraft(e.target.value)}
        onBlur={commit}
        onKeyDown={(e) => {
          if (e.key === "Enter") commit();
          else if (e.key === "Escape") setDraft(null);
        }}
      />
      <span id={unitId}>seconds</span>
    </div>
  );
}

function AlwaysOn() {
  return (
    <span className="always-on">
      <Icon.Check size={14} /> Always on
    </span>
  );
}

function General({ s, set }: { s: Settings; set: (p: Partial<Settings>) => void }) {
  return (
    <>
      <h3 className="settings-group">App launch</h3>
      <Row title={`Launch ${APP_NAME} at login`} description="Start the app automatically when you log in to your desktop.">
        <Toggle checked={s.launchAtStartup} onChange={(v) => set({ launchAtStartup: v })} />
      </Row>
      <Row title="Start minimized" description="When launched at login, start in the system tray without opening the window.">
        <Toggle checked={s.startMinimized} onChange={(v) => set({ startMinimized: v })} disabled={!s.launchAtStartup} />
      </Row>
      <h3 className="settings-group">App shutdown</h3>
      <Row title="When I close the window" description="Keeping the app in the tray lets it watch the connection and reconnect.">
        <Segmented
          value={s.closeToTray ? "tray" : "quit"}
          options={[
            { value: "tray", label: "Keep in tray" },
            { value: "quit", label: "Quit" },
          ]}
          onChange={(v) => set({ closeToTray: v === "tray" })}
        />
      </Row>
      <h3 className="settings-group">Appearance</h3>
      <Row title="Theme" description="Follow your desktop, or always use the same theme.">
        <Segmented
          value={s.theme}
          options={[
            { value: "system", label: "System" },
            { value: "dark", label: "Dark" },
            { value: "light", label: "Light" },
          ]}
          onChange={(v) => set({ theme: v })}
        />
      </Row>
      <Row title="Use the system title bar" description="Let your desktop draw the window title bar and buttons.">
        <Toggle checked={s.systemTitlebar} onChange={(v) => set({ systemTitlebar: v })} />
      </Row>
      <h3 className="settings-group">Notifications</h3>
      <Row title="Desktop notifications" description="Notify me when the VPN connects, disconnects or drops.">
        <Toggle checked={s.notifications} onChange={(v) => set({ notifications: v })} />
      </Row>
    </>
  );
}

function Vpn({ s, set }: { s: Settings; set: (p: Partial<Settings>) => void }) {
  return (
    <>
      <h3 className="settings-group">VPN protocol</h3>
      <Row
        title="Protocol"
        description="Automatic uses WireGuard® and falls back to OpenVPN when a WireGuard connection cannot be established."
      >
        <Segmented
          value={s.protocol}
          options={[
            { value: "auto", label: "Automatic" },
            { value: "wireguard", label: "WireGuard®" },
            { value: "openvpn", label: "OpenVPN" },
          ]}
          onChange={(v) => set({ protocol: v })}
        />
      </Row>
      <Row title="OpenVPN transport" description="TCP is slower but works better on restrictive networks and firewalls.">
        <Segmented
          value={s.transport}
          options={[
            { value: "udp", label: "UDP" },
            { value: "tcp", label: "TCP" },
          ]}
          onChange={(v) => set({ transport: v })}
          disabled={s.protocol === "wireguard"}
        />
      </Row>
      <h3 className="settings-group">Connection features</h3>
      <Row title="Disable IPv6 connections while connected" description="Prevents IPv6 traffic from bypassing the tunnel.">
        <AlwaysOn />
      </Row>
      <Row title="Use the VPN's DNS servers" description="DNS requests go through the tunnel (systemd-resolved or resolv.conf).">
        <AlwaysOn />
      </Row>
    </>
  );
}

function Privacy({ s, set, env }: { s: Settings; set: (p: Partial<Settings>) => void; env: { nft: boolean } }) {
  return (
    <>
      <h3 className="settings-group">Privacy settings</h3>
      <Row
        title="Automatic Kill Switch"
        description={
          <>
            If the VPN connection drops unexpectedly, all internet traffic is blocked until you reconnect or unblock it.
            Applied with nftables when the VPN connects.
            {!env.nft && <strong className="warn-text"> nftables (nft) is not installed.</strong>}
          </>
        }
      >
        <Toggle checked={s.killSwitch} onChange={(v) => set({ killSwitch: v })} disabled={!env.nft} />
      </Row>
      <Row title="Allow access to devices on the local network" description="Keep printers, NAS and other LAN devices reachable while the kill switch is active.">
        <Toggle checked={s.allowLan} onChange={(v) => set({ allowLan: v })} disabled={!s.killSwitch} />
      </Row>
      <Row title="Prevent DNS leaks" description="Your DNS requests are always handled inside the VPN tunnel.">
        <AlwaysOn />
      </Row>
      <Row title="IPv6 leak protection" description="IPv6 is disabled for the duration of the connection.">
        <AlwaysOn />
      </Row>
      <p className="settings-note">
        Changes to the kill switch apply to the next connection.
      </p>
    </>
  );
}

function Rules({ s, set }: { s: Settings; set: (p: Partial<Settings>) => void }) {
  return (
    <>
      <h3 className="settings-group">When the app starts</h3>
      <Row title="Connect on launch" description={`Connect the VPN as soon as ${APP_NAME} starts.`}>
        <Toggle checked={s.autoConnect} onChange={(v) => set({ autoConnect: v })} />
      </Row>
      <Row title="Connect to">
        <Select
          value={s.autoConnectTarget}
          options={[
            { value: "best", label: "Best location" },
            { value: "last", label: "Last used location" },
            { value: "selected", label: "Selected location" },
          ]}
          onChange={(v) => set({ autoConnectTarget: v })}
          disabled={!s.autoConnect}
        />
      </Row>
      <Row title="Delay connect on launch" description="Wait before connecting, for example until your network is ready.">
        <SecondsInput value={s.autoConnectDelay} max={120} disabled={!s.autoConnect} onChange={(v) => set({ autoConnectDelay: v })} />
      </Row>
      <Row title="Reconnect automatically" description="Try to restore the connection (up to 3 times) when it drops unexpectedly.">
        <Toggle checked={s.autoReconnect} onChange={(v) => set({ autoReconnect: v })} />
      </Row>
      <h3 className="settings-group">Wi-Fi protection</h3>
      <Row title="When joining an unsecured Wi-Fi network" description="Uses NetworkManager to detect open (unencrypted) Wi-Fi networks.">
        <Segmented
          value={s.wifiProtection}
          options={[
            { value: "off", label: "Do nothing" },
            { value: "connect", label: "Connect VPN" },
          ]}
          onChange={(v) => set({ wifiProtection: v })}
        />
      </Row>
    </>
  );
}

function Account() {
  const store = useStore();
  const [confirm, setConfirm] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const a = store.account;
  const close = () => {
    setConfirm(false);
    setError(null);
  };
  const logout = async () => {
    setBusy(true);
    setError(null);
    try {
      store.setAccount(await api.logout());
      setConfirm(false);
    } catch (e) {
      setError(errorText(e));
    } finally {
      setBusy(false);
    }
  };
  return (
    <>
      <h3 className="settings-group">VPN account</h3>
      <Row title="Username">
        <span className="value">{a?.username ?? "—"}</span>
      </Row>
      <Row title="Device name" description="The name this computer is registered with in your VPN account.">
        <span className="value">{a?.deviceName ?? "—"}</span>
      </Row>
      <div className="button-row">
        <button className="btn outline" onClick={() => api.open(LINKS.account)}>
          <Icon.External size={16} /> Manage account
        </button>
        <button className="btn danger" onClick={() => setConfirm(true)} disabled={busy}>
          <Icon.Logout size={16} /> Log out this device
        </button>
      </div>
      {confirm && (
        <Modal
          title="Log out?"
          onClose={busy ? undefined : close}
          actions={
            <>
              <button className="btn outline" onClick={close} disabled={busy}>
                Cancel
              </button>
              <button className="btn danger" disabled={busy} onClick={logout}>
                {busy ? <Spinner size={14} /> : null} Log out
              </button>
            </>
          }
        >
          The VPN will be disconnected and your password removed from this computer. The device stays registered so you can log in
          again later.
          {error && <Banner kind="error">{error}</Banner>}
        </Modal>
      )}
    </>
  );
}

function ComponentItem({ ok, label, detail }: { ok: boolean; label: string; detail?: string | null }) {
  return (
    <li className={ok ? "ok" : "missing"}>
      {ok ? <Icon.Check size={16} /> : <Icon.Alert size={16} />}
      <span>{label}</span>
      {detail && <small>{detail}</small>}
      <span className="sr-only">{ok ? "installed" : "missing"}</span>
    </li>
  );
}

function Help() {
  const store = useStore();
  const { env, setToast, refreshEnv } = store;
  const [log, setLog] = useState<string | null>(null);
  const [setupOpen, setSetupOpen] = useState(false);
  const [setupRunning, setSetupRunning] = useState(false);
  const [removeAsk, setRemoveAsk] = useState(false);
  const [removing, setRemoving] = useState(false);
  const [removeError, setRemoveError] = useState<string | null>(null);
  const [removeData, setRemoveData] = useState(false);

  useEffect(() => {
    refreshEnv();
  }, [refreshEnv]);

  const closeRemove = () => {
    setRemoveAsk(false);
    setRemoveError(null);
  };

  const remove = async () => {
    setRemoving(true);
    setRemoveError(null);
    let removed = false;
    try {
      const r = await api.runSystemUninstall(removeData);
      if (r.ok) {
        removed = true;
        setRemoveAsk(false);
        setToast(removeData ? "CipherGhost has been removed." : "CipherGhost has been removed. Your settings and VPN login were kept.");
        window.setTimeout(() => {
          void api.quit(false).catch(() => undefined);
        }, 1500);
      } else {
        setRemoveError(r.message ?? "Removal failed.");
      }
    } catch (e) {
      setRemoveError(errorText(e));
    } finally {
      setRemoving(false);
      if (!removed) refreshEnv();
    }
  };

  const showLogs = async () => {
    try {
      const l = await api.logs();
      const session = store.getLog().join("\n");
      setLog(`# Session log\n${session || "(empty)"}\n\n# Last OpenVPN log\n${l.openvpn || "(none)"}`);
    } catch (e) {
      setToast(errorText(e));
    }
  };

  const copyLog = async () => {
    if (log == null) return;
    try {
      if (!navigator.clipboard) throw new Error("The clipboard is not available.");
      await navigator.clipboard.writeText(log);
      setToast("Logs copied to the clipboard.");
    } catch (e) {
      setToast(errorText(e));
    }
  };

  return (
    <>
      <h3 className="settings-group">About</h3>
      <Row title={APP_NAME} description={`${APP_TAGLINE}. An independent app built on the official command line client.`}>
        <span className="value">v{env?.appVersion}</span>
      </Row>
      <Row
        title="VPN engine (official CLI)"
        description={env?.cliUpdateAvailable ? `A newer bundled engine (${env.bundledCliVersion}) can be installed.` : "Bundled with this application."}
      >
        <span className="value">{env?.cliVersion ?? (env?.cliInstalled ? "installed" : "not installed")}</span>
      </Row>

      <h3 className="settings-group">System components</h3>
      <ul className="components">
        <ComponentItem ok={!!env?.cliInstalled} label="VPN engine (official CLI)" detail={env?.cliVersion} />
        <ComponentItem
          ok={!!env?.helperInstalled && !!env?.policyInstalled && !env?.helperOutdated}
          label="Privileged helper & polkit policy"
          detail={env?.helperOutdated ? "update available" : null}
        />
        <ComponentItem ok={!!env?.openvpn} label="OpenVPN" />
        <ComponentItem ok={!!env?.wireguard} label="WireGuard tools" />
        <ComponentItem ok={!!env?.nft} label="nftables (kill switch)" />
        <ComponentItem ok={!!env?.pkexec} label="polkit (pkexec)" />
      </ul>
      {!env?.homeOk && (
        <Banner kind="warn">The VPN engine requires your home directory to be /home/{store.user}.</Banner>
      )}
      <div className="button-row">
        <button className="btn outline" onClick={() => setSetupOpen(true)} disabled={!env?.payloadAvailable}>
          <Icon.Refresh size={16} /> {env?.needsSetup || env?.cliUpdateAvailable ? "Install components" : "Repair installation"}
        </button>
        <button className="btn danger" disabled={removing} onClick={() => setRemoveAsk(true)}>
          Uninstall CipherGhost
        </button>
      </div>
      {setupOpen && (
        <Modal
          title="System setup"
          onClose={setupRunning ? undefined : () => setSetupOpen(false)}
          actions={
            <button className="btn outline" onClick={() => setSetupOpen(false)} disabled={setupRunning}>
              Close
            </button>
          }
        >
          <SetupRunner onRunningChange={setSetupRunning} />
        </Modal>
      )}
      {removeAsk && (
        <Modal
          title="Uninstall CipherGhost?"
          onClose={removing ? undefined : closeRemove}
          actions={
            <>
              <button className="btn outline" disabled={removing} onClick={closeRemove}>
                Cancel
              </button>
              <button className="btn danger" disabled={removing} onClick={remove}>
                {removing && <Spinner size={14} />} {removing ? "Removing" : "Uninstall"}
              </button>
            </>
          }
        >
          {env?.isAppimage ? (
            <p>
              This removes the privileged helper, the polkit policy, the VPN engine installed by this app and the AppImage file itself.
              The VPN will be disconnected and the kill switch turned off. Distribution packages such as OpenVPN stay installed.
            </p>
          ) : (
            <p>
              This removes the CipherGhost package with your distribution&apos;s package manager, along with the VPN engine and system
              components it installed. The VPN will be disconnected and the kill switch turned off. Distribution packages such as
              OpenVPN stay installed.
            </p>
          )}
          <label className="check-row">
            <input
              type="checkbox"
              checked={removeData}
              disabled={removing}
              onChange={(e) => setRemoveData(e.target.checked)}
            />
            <span>
              <strong>Also remove my settings and VPN login</strong>
              <small>Deletes ~/.cyberghost, ~/.config/cipherghost, the autostart entry and the app cache and data.</small>
            </span>
          </label>
          <p>You need your administrator password. CipherGhost closes after removal.</p>
          {removeError && <Banner kind="error">{removeError}</Banner>}
        </Modal>
      )}

      <h3 className="settings-group">Support</h3>
      <div className="button-row">
        <button className="btn outline" onClick={() => api.open(LINKS.support)}>
          <Icon.External size={16} /> Knowledge base
        </button>
        <button className="btn outline" onClick={showLogs}>
          <Icon.Terminal size={16} /> Show logs
        </button>
      </div>
      {log != null && (
        <div className="log-view">
          <div className="log-tools">
            <button className="btn small outline" onClick={copyLog}>
              <Icon.Copy size={14} /> Copy
            </button>
            <button className="btn small outline" onClick={() => setLog(null)}>
              Hide
            </button>
          </div>
          <pre>{log}</pre>
        </div>
      )}
      <p className="settings-note">
        CyberGhost is a trademark of its owner. {APP_NAME} is an independent app and is not affiliated with it.
      </p>
    </>
  );
}

export function SettingsView({ section, onSection, wide }: { section: SettingsSection; onSection: (s: SettingsSection) => void; wide: boolean }) {
  const store = useStore();
  const s = store.settings;
  if (!s || !store.env) return null;
  const set = (p: Partial<Settings>) => store.updateSettings(p);
  return (
    <section className={`settings ${wide ? "wide" : "narrow"}`}>
      <nav className="settings-nav" aria-label="Settings sections">
        {SECTIONS.map((x) => {
          const I = Icon[x.icon] as (p: { size?: number }) => ReturnType<typeof Icon.Gear>;
          return (
            <button
              key={x.id}
              className={section === x.id ? "active" : ""}
              onClick={() => onSection(x.id)}
              title={x.label}
              aria-current={section === x.id ? "page" : undefined}
            >
              <I size={18} />
              <span>{x.label}</span>
            </button>
          );
        })}
      </nav>
      <div className="settings-content">
        <h2 className="settings-title">{SECTIONS.find((x) => x.id === section)?.label}</h2>
        {section === "general" && <General s={s} set={set} />}
        {section === "vpn" && <Vpn s={s} set={set} />}
        {section === "privacy" && <Privacy s={s} set={set} env={store.env} />}
        {section === "rules" && <Rules s={s} set={set} />}
        {section === "account" && <Account />}
        {section === "help" && <Help />}
      </div>
    </section>
  );
}
