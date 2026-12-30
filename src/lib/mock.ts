// Development-only backend mock, used when the UI runs in a plain browser
// (vite dev without Tauri). Scenario through the URL:
//   ?screen=setup|login|main&phase=connected&expanded=1&theme=light&view=settings
import { mockIPC, mockWindows } from "@tauri-apps/api/mocks";
import { emit } from "@tauri-apps/api/event";
import type { City, ConnectTarget, Country, Server, Settings, StreamingService, VpnStatus } from "./types";

const COUNTRIES: Country[] = [
  ["AE", "United Arab Emirates"], ["AR", "Argentina"], ["AT", "Austria"], ["AU", "Australia"], ["BE", "Belgium"],
  ["BR", "Brazil"], ["CA", "Canada"], ["CH", "Switzerland"], ["CZ", "Czechia"], ["DE", "Germany"], ["DK", "Denmark"],
  ["ES", "Spain"], ["FI", "Finland"], ["FR", "France"], ["GB", "United Kingdom"], ["IE", "Ireland"], ["IT", "Italy"],
  ["JP", "Japan"], ["NL", "Netherlands"], ["NO", "Norway"], ["PL", "Poland"], ["PT", "Portugal"], ["SE", "Sweden"],
  ["SG", "Singapore"], ["US", "United States"],
].map(([code, name]) => ({ code, name }));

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
].map(([name, countryCode]) => ({ name, countryCode }));

const params = new URLSearchParams(location.search);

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
  theme: (params.get("theme") as "dark" | "light") || "dark",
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
  homeGeo: { ip: "203.0.113.7", city: "Lyon", country: "FR", lat: 45.76, lon: 4.84 },
  expanded: params.get("expanded") === "1",
  onboardingDone: true,
};

const connectedTarget: ConnectTarget = { kind: "city", serverType: "traffic", countryCode: "FR", countryName: "France", city: "Paris" };

let status: VpnStatus = {
  phase: (params.get("phase") as VpnStatus["phase"]) || "disconnected",
  protocol: params.get("phase") === "connected" ? "wireguard" : null,
  iface: null,
  server: params.get("phase") === "connected" ? "paris-s404-i03" : null,
  target: params.get("phase") === "connected" || params.get("phase") === "connecting" ? connectedTarget : null,
  connectedSince: params.get("phase") === "connected" ? Date.now() - 754_000 : null,
  rxBytes: 48_213_337,
  txBytes: 3_904_112,
  rxRate: 1_240_000,
  txRate: 86_000,
  killswitch: settings.killSwitch,
  blocked: params.get("blocked") === "1",
  progress: params.get("phase") === "connecting" ? "Selecting the best server" : null,
  lastError: params.get("error"),
  publicIp:
    params.get("phase") === "connected"
      ? { ip: "198.51.100.42", city: "Paris", country: "FR" }
      : { ip: "203.0.113.7", city: "Lyon", country: "FR" },
};

const screen = params.get("screen") || "main";

function environment() {
  return {
              appVersion: "1.0.0",
              cliInstalled: screen !== "setup",
              cliVersion: screen !== "setup" ? "1.6.0" : null,
              bundledCliVersion: "1.6.0",
              cliUpdateAvailable: false,
              helperInstalled: screen !== "setup",
              helperOutdated: false,
              policyInstalled: screen !== "setup",
              openvpn: true,
              wireguard: screen !== "setup",
              nft: true,
              pkexec: true,
              isAppimage: screen === "setup",
              payloadAvailable: true,
              homeOk: true,
              distro: "Fedora Linux 45 (KDE Plasma Desktop Edition)",
              needsSetup: screen === "setup",
              missing: screen === "setup" ? ["CyberGhost CLI engine", "Privileged helper", "WireGuard tools"] : [],
            };
}

function push() {
  emit("vpn-status", status);
}

export function installMock() {
  mockWindows("main");
  mockIPC(
    async (cmd, args) => {
      const a = (args ?? {}) as Record<string, unknown>;
      switch (cmd) {
        case "bootstrap":
          return {
            environment: environment(),
            account: { loggedIn: screen === "main", username: screen === "main" ? "ghost.user@example.com" : null, deviceName: "fedora-pc", configured: true },
            settings,
            status,
            user: "demo",
            autostarted: false,
          };
        case "get_environment":
          return environment();
        case "list_countries":
          await new Promise((r) => setTimeout(r, 250));
          return COUNTRIES;
        case "list_streaming_services":
          return SERVICES;
        case "list_cities":
          return CITIES[String(a.countryCode)] ?? [{ name: "Capital", instances: 12, load: 22 }];
        case "list_servers": {
          const city = String(a.city).toLowerCase().replace(/\s/g, "");
          return Array.from({ length: 12 }, (_, i): Server => ({ name: `${city}-s404-i${String(i + 1).padStart(2, "0")}`, city: String(a.city), load: 15 + ((i * 17) % 60) }));
        }
        case "update_settings":
          Object.assign(settings, a.patch as Partial<Settings>);
          return settings;
        case "get_settings":
          return settings;
        case "connect": {
          const t = (a.target as ConnectTarget | null) ?? { kind: "country", serverType: "traffic", countryCode: "FR", countryName: "France", city: "Paris" };
          status = { ...status, phase: "connecting", target: t, progress: "Selecting the best server", lastError: null };
          push();
          await new Promise((r) => setTimeout(r, 1500));
          status = { ...status, phase: "connected", protocol: "wireguard", server: "paris-s404-i03", connectedSince: Date.now(), progress: null, publicIp: { ip: "198.51.100.42", city: "Paris", country: "FR" } };
          push();
          return status;
        }
        case "disconnect":
          status = { ...status, phase: "disconnected", protocol: null, server: null, connectedSince: null, publicIp: { ip: "203.0.113.7", city: "Lyon", country: "FR" } };
          push();
          return status;
        case "get_status":
          return status;
        case "get_logs":
          return { openvpn: "2026-12-30 00:52:05 Initialization Sequence Completed" };
        case "set_window_mode":
          settings.expanded = Boolean(a.expanded);
          return null;
        default:
          return null;
      }
    },
    { shouldMockEvents: true },
  );
}

