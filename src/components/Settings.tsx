import { useEffect, useState, type ReactNode } from "react";
import { api, errorText, LINKS } from "../lib/api";
import { useStore } from "../lib/store";
import type { Settings } from "../lib/types";
import { Banner, Modal, Spinner, Toggle } from "./Common";
import { Icon } from "./Icons";
import { SetupRunner } from "./Setup";

export type SettingsSection = "general" | "vpn" | "privacy" | "rules" | "account" | "help";

const SECTIONS: { id: SettingsSection; label: string; icon: keyof typeof Icon }[] = [
  { id: "general", label: "General", icon: "Gear" },
  { id: "vpn", label: "CyberGhost VPN", icon: "Network" },
  { id: "privacy", label: "Privacy", icon: "Shield" },
  { id: "rules", label: "Smart rules", icon: "Wand" },
  { id: "account", label: "My Account", icon: "User" },
  { id: "help", label: "Help & About", icon: "Help" },
];

function Row({ title, description, children }: { title: string; description?: ReactNode; children: ReactNode }) {
  return (
    <div className="setting-row">
      <div className="setting-text">
        <span className="setting-title">{title}</span>
        {description && <span className="setting-desc">{description}</span>}
      </div>
      <div className="setting-control">{children}</div>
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
  return (
    <div className={`segmented ${disabled ? "disabled" : ""}`} role="radiogroup">
      {options.map((o) => (
        <button
          key={o.value}
          role="radio"
          aria-checked={value === o.value}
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
      <Row title="Launch CyberGhost VPN at login" description="Start the app automatically when you log in to your desktop.">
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
      <Row title="Theme" description="Go bright or join the dark side.">
        <Segmented
          value={s.theme}
          options={[
            { value: "dark", label: "Dark" },
            { value: "light", label: "Light" },
          ]}
          onChange={(v) => set({ theme: v })}
        />
      </Row>
      <Row title="Use the system title bar" description="Show your desktop's window decorations instead of the CyberGhost title bar.">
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
      <Row title="Use CyberGhost DNS servers" description="DNS requests go through the tunnel (systemd-resolved or resolv.conf).">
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
      <h3 className="settings-group">CyberGhost launch rules</h3>
      <Row title="Connect on launch" description="Automatically connect the VPN when CyberGhost VPN starts.">
        <Toggle checked={s.autoConnect} onChange={(v) => set({ autoConnect: v })} />
      </Row>
      <Row title="Connect to">
        <select
          className="select"
          value={s.autoConnectTarget}
          onChange={(e) => set({ autoConnectTarget: e.target.value as Settings["autoConnectTarget"] })}
          disabled={!s.autoConnect}
        >
          <option value="best">Best location</option>
          <option value="last">Last used location</option>
          <option value="selected">Selected location</option>
        </select>
      </Row>
      <Row title="Delay connect on launch" description="Wait before connecting, for example until your network is ready.">
        <div className="number-input">
          <input
            type="number"
            min={0}
            max={120}
            value={s.autoConnectDelay}
            disabled={!s.autoConnect}
            onChange={(e) => set({ autoConnectDelay: Math.max(0, Math.min(120, Number(e.target.value) || 0)) })}
          />
          <span>seconds</span>
        </div>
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
  const a = store.account;
  return (
    <>
      <h3 className="settings-group">My Account</h3>
      <Row title="Username">
        <span className="value">{a?.username ?? "—"}</span>
      </Row>
      <Row title="Device name" description="The name this computer is registered with in your CyberGhost account.">
        <span className="value">{a?.deviceName ?? "—"}</span>
      </Row>
      <div className="button-row">
        <button className="btn ghost" onClick={() => api.open(LINKS.account)}>
          <Icon.External size={16} /> Manage account
        </button>
        <button className="btn danger" onClick={() => setConfirm(true)} disabled={busy}>
          <Icon.Logout size={16} /> Log out this device
        </button>
      </div>
      {confirm && (
        <Modal
          title="Log out?"
          onClose={() => setConfirm(false)}
          actions={
            <>
              <button className="btn ghost" onClick={() => setConfirm(false)}>
                Cancel
              </button>
              <button
                className="btn danger"
                disabled={busy}
                onClick={async () => {
                  setBusy(true);
                  try {
                    store.setAccount(await api.logout());
                  } catch (e) {
                    store.setToast(errorText(e));
                  } finally {
                    setBusy(false);
                    setConfirm(false);
                  }
                }}
              >
                {busy ? <Spinner size={14} /> : null} Log out
              </button>
            </>
          }
        >
          The VPN will be disconnected and your password removed from this computer. The device stays registered so you can log in
          again later.
        </Modal>
      )}
    </>
  );
}

function Help() {
  const store = useStore();
  const env = store.env;
  const [log, setLog] = useState<string | null>(null);
  const [setupOpen, setSetupOpen] = useState(false);
  const [removing, setRemoving] = useState(false);

  useEffect(() => {
    store.refreshEnv();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  const Item = ({ ok, label, detail }: { ok: boolean; label: string; detail?: string | null }) => (
    <li className={ok ? "ok" : "missing"}>
      {ok ? <Icon.Check size={16} /> : <Icon.Alert size={16} />}
      <span>{label}</span>
      {detail && <small>{detail}</small>}
    </li>
  );

  return (
    <>
      <h3 className="settings-group">About</h3>
      <Row title="CyberGhost VPN for Linux" description="Unofficial desktop GUI for the official CyberGhost VPN Linux CLI.">
        <span className="value">v{env?.appVersion}</span>
      </Row>
      <Row
        title="CyberGhost CLI engine"
        description={env?.cliUpdateAvailable ? `A newer bundled engine (${env.bundledCliVersion}) can be installed.` : "Bundled with this application."}
      >
        <span className="value">{env?.cliVersion ?? (env?.cliInstalled ? "installed" : "not installed")}</span>
      </Row>

      <h3 className="settings-group">System components</h3>
      <ul className="components">
        <Item ok={!!env?.cliInstalled} label="CyberGhost CLI engine" detail={env?.cliVersion} />
        <Item ok={!!env?.helperInstalled && !!env?.policyInstalled && !env?.helperOutdated} label="Privileged helper & polkit policy" detail={env?.helperOutdated ? "update available" : null} />
        <Item ok={!!env?.openvpn} label="OpenVPN" />
        <Item ok={!!env?.wireguard} label="WireGuard tools" />
        <Item ok={!!env?.nft} label="nftables (kill switch)" />
        <Item ok={!!env?.pkexec} label="polkit (pkexec)" />
      </ul>
      {!env?.homeOk && (
        <Banner kind="warn">The CyberGhost CLI requires your home directory to be /home/{store.user}.</Banner>
      )}
      <div className="button-row">
        <button className="btn ghost" onClick={() => setSetupOpen(true)} disabled={!env?.payloadAvailable}>
          <Icon.Refresh size={16} /> {env?.needsSetup || env?.cliUpdateAvailable ? "Install components" : "Repair installation"}
        </button>
        {env?.isAppimage && env.helperInstalled && (
          <button
            className="btn ghost"
            disabled={removing}
            onClick={async () => {
              setRemoving(true);
              try {
                const r = await api.runSystemUninstall();
                store.setToast(r.ok ? "System components removed." : r.message ?? "Removal failed.");
              } catch (e) {
                store.setToast(errorText(e));
              } finally {
                setRemoving(false);
                store.refreshEnv();
              }
            }}
          >
            Remove system components
          </button>
        )}
      </div>
      {setupOpen && (
        <Modal title="System setup" onClose={() => setSetupOpen(false)} actions={<button className="btn ghost" onClick={() => setSetupOpen(false)}>Close</button>}>
          <SetupRunner onDone={() => store.refreshEnv()} />
        </Modal>
      )}

      <h3 className="settings-group">Support</h3>
      <div className="button-row">
        <button className="btn ghost" onClick={() => api.open(LINKS.support)}>
          <Icon.External size={16} /> Knowledge base
        </button>
        <button
          className="btn ghost"
          onClick={async () => {
            const l = await api.logs();
            const session = store.log.join("\n");
            setLog(`# Session log\n${session || "(empty)"}\n\n# Last OpenVPN log\n${l.openvpn || "(none)"}`);
          }}
        >
          <Icon.Terminal size={16} /> Show logs
        </button>
      </div>
      {log != null && (
        <div className="log-view">
          <div className="log-tools">
            <button className="btn small ghost" onClick={() => navigator.clipboard?.writeText(log)}>
              <Icon.Copy size={14} /> Copy
            </button>
            <button className="btn small ghost" onClick={() => setLog(null)}>
              Hide
            </button>
          </div>
          <pre>{log}</pre>
        </div>
      )}
      <p className="settings-note">
        CyberGhost is a trademark of its owner. This application is an independent interface for the CyberGhost Linux command line client
        and is not affiliated with CyberGhost S.R.L.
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
      <nav className="settings-nav">
        {wide && <h2>Settings</h2>}
        {SECTIONS.map((x) => {
          const I = Icon[x.icon] as (p: { size?: number }) => ReturnType<typeof Icon.Gear>;
          return (
            <button key={x.id} className={section === x.id ? "active" : ""} onClick={() => onSection(x.id)} title={x.label}>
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
