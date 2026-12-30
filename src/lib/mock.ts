// Development-only backend mock, used when the UI runs in a plain browser
// (vite dev without Tauri). Scenario through the URL:
//   ?screen=setup|login|main&phase=connected&expanded=1&theme=light&ks=1&blocked=1&error=…
//   &fail=1 (connections fail) &warn=… (warning after connecting) &drop=8 (connection drops after 8 s)
//   &savefail=1 (settings cannot be saved)
// window.cgMock.emit("quit-requested") fires backend events by hand.
import { mockIPC, mockWindows } from "@tauri-apps/api/mocks";
import { emit } from "@tauri-apps/api/event";
import { distanceTo, homePoint } from "./format";
import type { AccountInfo, City, CityIndex, ConnectTarget, Country, Environment, ProgressEvent, Server, Settings, StreamingService, VpnStatus } from "./types";

const COUNTRIES: Country[] = [
  ["AE", "United Arab Emirates"], ["AR", "Argentina"], ["AT", "Austria"], ["AU", "Australia"], ["BE", "Belgium"],
  ["BR", "Brazil"], ["CA", "Canada"], ["CH", "Switzerland"], ["CZ", "Czechia"], ["DE", "Germany"], ["DK", "Denmark"],
  ["ES", "Spain"], ["FI", "Finland"], ["FR", "France"], ["GB", "United Kingdom"], ["IE", "Ireland"], ["IT", "Italy"],
  ["JP", "Japan"], ["NL", "Netherlands"], ["NO", "Norway"], ["PL", "Poland"], ["PT", "Portugal"], ["SE", "Sweden"],
  ["SG", "Singapore"], ["US", "United States"],
].map(([code, name]) => ({ code: code!, name: name! }));

const CITIES: Record<string, City[]> = {
  FR: [
    { name: "Marseille", instances: 52, load: 30 },
    { name: "Paris", instances: 354, load: 31 },
    { name: "Strasbourg", instances: 99, load: 36 },
  ],
  US: [
    { name: "Atlanta", instances: 120, load: 44 },
    { name: "Los Angeles", instances: 210, load: 61 },
    { name: "New York", instances: 280, load: 78 },
  ],
};

const SERVICES: StreamingService[] = [
  ["Netflix US", "US"], ["Disney Plus US", "US"], ["BBC iPlayer", "GB"], ["Netflix FR", "FR"], ["Canal+ FR", "FR"],
  ["HBO Max CH", "CH"], ["Crave TV CA", "CA"], ["Netflix JP", "JP"], ["YouTube US", "US"],
].map(([name, countryCode]) => ({ name: name!, countryCode: countryCode! }));

const params = new URLSearchParams(location.search);
const screen = params.get("screen") || "main";
const startPhase = (params.get("phase") as VpnStatus["phase"]) || "disconnected";
const HOME_IP = { ip: "203.0.113.7", city: "Lyon", country: "FR" };

const sleep = (ms: number) => new Promise((r) => setTimeout(r, ms));
const clone = <T,>(v: T): T => structuredClone(v);

const settings: Settings = {
  protocol: "auto",
  transport: "udp",
  killSwitch: params.get("ks") === "1",
  allowLan: true,
  autoConnect: false,
  autoConnectTarget: "best",
  autoConnectDelay: 0,
  autoReconnect: true,
  launchAtStartup: false,
  startMinimized: false,
  closeToTray: true,
  notifications: true,
  theme: (params.get("theme") as Settings["theme"]) || "system",
  systemTitlebar: false,
  wifiProtection: "off",
  favorites: [
    { kind: "country", serverType: "traffic", countryCode: "FR", countryName: "France" },
    { kind: "country", serverType: "traffic", countryCode: "DE", countryName: "Germany" },
    { kind: "country", serverType: "traffic", countryCode: "US", countryName: "United States" },
  ],
  recents: [],
  lastTarget: null,
  selectedTarget: null,
  homeGeo: { ...HOME_IP, lat: 45.76, lon: 4.84 },
  expanded: params.get("expanded") === "1",
  onboardingDone: true,
};

const account: AccountInfo = {
  loggedIn: screen === "main",
  username: screen === "main" ? "ghost.user@example.com" : null,
  deviceName: "fedora-pc",
  configured: true,
};

let installed = screen !== "setup";

const live = startPhase === "connected";
let status: VpnStatus = {
  seq: 1,
  phase: startPhase,
  protocol: live ? "wireguard" : null,
  iface: live ? "cyberghost" : null,
  server: live ? "paris-s404-i03" : null,
  // What the backend reports after resolving "Best location".
  target: live || startPhase === "connecting" ? { kind: "country", serverType: "traffic", countryCode: "FR", countryName: "France", city: "Paris" } : null,
  connectedSince: live ? Date.now() - 754_000 : null,
  rxBytes: 48_213_337,
  txBytes: 3_904_112,
  rxRate: 1_240_000,
  txRate: 86_000,
  killswitch: settings.killSwitch,
  blocked: params.get("blocked") === "1",
  progress: startPhase === "connecting" ? "Selecting the best server" : null,
  lastError: params.get("error"),
  publicIp: live ? { ip: "198.51.100.42", city: "Paris", country: "FR" } : HOME_IP,
};

function environment(): Environment {
  return {
    appVersion: "1.0.0",
    cliInstalled: installed,
    cliVersion: installed ? "1.6.0" : null,
    bundledCliVersion: "1.6.0",
    cliUpdateAvailable: false,
    helperInstalled: installed,
    helperOutdated: false,
    policyInstalled: installed,
    openvpn: true,
    wireguard: installed,
    nft: true,
    pkexec: true,
    isAppimage: true,
    payloadAvailable: true,
    homeOk: true,
    distro: "Fedora Linux 45 (KDE Plasma Desktop Edition)",
    needsSetup: !installed,
    missing: installed ? [] : ["VPN engine (official CLI)", "Privileged helper", "WireGuard tools"],
  };
}

function update(patch: Partial<VpnStatus>) {
  status = { ...status, ...patch, seq: status.seq + 1 };
  emit("vpn-status", clone(status));
}

function saved() {
  emit("settings-changed", clone(settings));
}

function progress(event: string, kind: ProgressEvent["kind"], text: string) {
  emit(event, { kind, text } satisfies ProgressEvent);
}

// Traffic counters, once per second while connected (like the backend monitor).
setInterval(() => {
  if (status.phase !== "connected") return;
  const rx = 600_000 + Math.random() * 1_400_000;
  const tx = 40_000 + Math.random() * 90_000;
  update({ rxBytes: status.rxBytes + rx, txBytes: status.txBytes + tx, rxRate: rx, txRate: tx });
}, 1000);

function nearestCountry(): Country {
  const home = homePoint(settings.homeGeo);
  return COUNTRIES.reduce((best, c) => ((distanceTo(c.code, home) ?? 1e9) < (distanceTo(best.code, home) ?? 1e9) ? c : best));
}

function citiesOf(code: string): City[] {
  const n = code.charCodeAt(0) + code.charCodeAt(1);
  return CITIES[code] ?? [{ name: `${code} City`, instances: 8 + (n % 40), load: 12 + ((n * 7) % 70) }];
}

const cityIndexes: Partial<Record<"traffic" | "torrent", CityIndex>> = {};
const indexing = new Set<string>();

/** Same rules as the backend: "best" becomes the nearest country, a country gets its least loaded city. */
function resolve(target: ConnectTarget): ConnectTarget {
  const t = { ...target };
  if (t.kind === "best" || !t.countryCode) {
    const c = nearestCountry();
    Object.assign(t, { kind: "country", countryCode: c.code, countryName: c.name });
  }
  if (t.kind === "country" && !t.city && !t.service) {
    t.city = citiesOf(t.countryCode!).reduce((a, b) => (b.load < a.load ? b : a)).name;
  }
  return t;
}

function remember(target: ConnectTarget) {
  if (target.kind === "best") return;
  const key = JSON.stringify(target);
  settings.lastTarget = target;
  settings.recents = [target, ...settings.recents.filter((t) => JSON.stringify(t) !== key)].slice(0, 5);
  saved();
}

let cancelled = false;
let dropTimer: number | undefined;

async function connect(target: ConnectTarget | null): Promise<VpnStatus> {
  if (status.phase === "connecting" || status.phase === "disconnecting") throw "Please wait for the current operation to finish.";
  cancelled = false;
  const requested = target ?? settings.selectedTarget ?? { kind: "best", serverType: "traffic" };
  update({ phase: "connecting", progress: "Preparing connection", lastError: null, target: requested, server: null });
  const steps = ["Finding the best location", "Selecting the best server", "Establishing the tunnel"];
  let resolved = requested;
  for (const [i, step] of steps.entries()) {
    await sleep(600);
    if (cancelled) break;
    if (i === 0) {
      resolved = resolve(requested);
      update({ progress: step, target: resolved });
    } else update({ progress: step });
  }
  if (cancelled) return clone(status);
  if (params.get("fail") === "1") {
    update({ phase: "disconnected", progress: null, lastError: "The VPN connection could not be established.", blocked: settings.killSwitch && status.blocked });
    return clone(status);
  }
  const city = resolved.city ?? "capital";
  update({
    phase: "connected",
    protocol: settings.protocol === "openvpn" ? "openvpn" : "wireguard",
    iface: settings.protocol === "openvpn" ? "tun0" : "cyberghost",
    server: resolved.server ?? `${city.toLowerCase().replace(/\s/g, "")}-s404-i03`,
    target: resolved,
    connectedSince: Date.now(),
    progress: null,
    rxBytes: 0,
    txBytes: 0,
    rxRate: 0,
    txRate: 0,
    killswitch: settings.killSwitch,
    blocked: false,
    lastError: params.get("warn"),
    publicIp: { ip: "198.51.100.42", city: resolved.city ?? null, country: resolved.countryCode ?? null },
  });
  remember(requested);
  const drop = Number(params.get("drop"));
  if (drop > 0) {
    window.clearTimeout(dropTimer);
    dropTimer = window.setTimeout(() => {
      if (status.phase !== "connected") return;
      update({
        phase: "disconnected",
        protocol: null,
        iface: null,
        server: null,
        connectedSince: null,
        rxRate: 0,
        txRate: 0,
        blocked: settings.killSwitch,
        lastError: "The VPN connection was lost.",
        publicIp: settings.killSwitch ? null : HOME_IP,
      });
      emit("connection-lost", null);
    }, drop * 1000);
  }
  return clone(status);
}

async function disconnect(): Promise<VpnStatus> {
  window.clearTimeout(dropTimer);
  if (status.phase === "connecting") {
    cancelled = true;
    update({ progress: "Cancelling" });
    await sleep(400);
  } else if (status.phase === "connected") {
    update({ phase: "disconnecting", progress: "Disconnecting" });
    await sleep(700);
  }
  update({ phase: "disconnected", protocol: null, iface: null, server: null, connectedSince: null, progress: null, rxRate: 0, txRate: 0, blocked: false, publicIp: HOME_IP });
  return clone(status);
}

async function systemTask(lines: [string, string][]) {
  for (const [step, line] of lines) {
    await sleep(500);
    progress("setup-progress", "step", step);
    progress("setup-progress", "line", line);
  }
}

export function installMock() {
  mockWindows("main");
  (window as unknown as { cgMock: unknown }).cgMock = { emit };
  mockIPC(
    async (cmd, args) => {
      const a = (args ?? {}) as Record<string, unknown>;
      switch (cmd) {
        case "bootstrap":
          return clone({ environment: environment(), account, settings, status, user: "demo", autostarted: false });
        case "get_environment":
          return environment();
        case "get_account":
          return clone(account);
        case "login": {
          for (const step of ["Checking your account", "Registering this device"]) {
            progress("login-progress", "step", step);
            await sleep(500);
          }
          if (a.password === "wrong") throw "Wrong username or password.";
          Object.assign(account, { loggedIn: true, username: String(a.username) });
          return clone(account);
        }
        case "logout":
          if (status.phase !== "disconnected") await disconnect();
          Object.assign(account, { loggedIn: false });
          return clone(account);
        case "run_system_setup":
          await systemTask([
            ["Installing the distribution packages", "dnf install -y openvpn wireguard-tools nftables"],
            ["Installing the VPN engine", "installed /usr/local/cyberghost (1.6.0)"],
            ["Installing the privileged helper", "installed /usr/libexec/cipherghost/cipherghost-helper"],
          ]);
          installed = true;
          return { ok: true, message: null, log: [] };
        case "run_system_uninstall":
          if (status.phase !== "disconnected") await disconnect();
          await systemTask([
            ["Removing the CipherGhost package", "removed the application and its components"],
            ...(a.removeData ? [["Removing settings and VPN login", "removed ~/.cyberghost and ~/.config/cipherghost"] as [string, string]] : []),
          ]);
          installed = false;
          return { ok: true, message: null, log: [] };
        case "list_countries":
          await sleep(250);
          return COUNTRIES;
        case "list_streaming_services":
          await sleep(250);
          return SERVICES;
        case "list_cities":
          await sleep(300);
          return citiesOf(String(a.countryCode));
        case "list_servers": {
          await sleep(300);
          const city = String(a.city).toLowerCase().replace(/\s/g, "");
          return Array.from({ length: 12 }, (_, i): Server => ({ name: `${city}-s404-i${String(i + 1).padStart(2, "0")}`, city: String(a.city), load: 15 + ((i * 17) % 60) }));
        }
        case "city_index": {
          // Like the backend: answer with the last index and build a new one in the background.
          const serverType = a.serverType === "torrent" ? "torrent" : "traffic";
          const built = cityIndexes[serverType];
          if (!built && !indexing.has(serverType)) {
            indexing.add(serverType);
            sleep(2500).then(() => {
              indexing.delete(serverType);
              cityIndexes[serverType] = {
                protocol: "wireguard",
                serverType,
                updated: Math.floor(Date.now() / 1000),
                complete: true,
                countries: COUNTRIES.map((c) => ({ code: c.code, cities: citiesOf(c.code) })),
                building: false,
              };
              emit("city-index", clone(cityIndexes[serverType]));
            });
          }
          return (
            built ?? { protocol: "wireguard", serverType, updated: 0, complete: false, countries: [], building: indexing.has(serverType) }
          );
        }
        case "refresh_lists":
          return null;
        case "update_settings": {
          if (params.get("savefail") === "1") throw "The settings could not be saved.";
          Object.assign(settings, a.patch as Partial<Settings>);
          saved();
          return clone(settings);
        }
        case "get_settings":
          return clone(settings);
        case "connect":
          return connect((a.target as ConnectTarget | null) ?? null);
        case "disconnect":
          return disconnect();
        case "unblock_killswitch":
          update({ blocked: false, killswitch: false, publicIp: HOME_IP });
          return clone(status);
        case "get_status":
        case "refresh_ip":
          return clone(status);
        case "get_logs":
          return { openvpn: "2026-12-30 00:52:05 Initialization Sequence Completed" };
        case "set_window_mode":
          settings.expanded = Boolean(a.expanded);
          saved();
          return null;
        case "quit_app":
          if (a.disconnect) await disconnect();
          console.info("[mock] quit_app", a);
          return null;
        case "hide_window":
          return null;
        default:
          return null;
      }
    },
    { shouldMockEvents: true },
  );
}
