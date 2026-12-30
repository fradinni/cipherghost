export type Phase = "disconnected" | "connecting" | "connected" | "disconnecting";
export type ServerType = "traffic" | "torrent" | "streaming";

export interface ConnectTarget {
  kind: "best" | "country" | "city" | "server" | "service";
  serverType: ServerType;
  countryCode?: string | null;
  countryName?: string | null;
  city?: string | null;
  server?: string | null;
  service?: string | null;
}

export interface GeoInfo {
  ip: string;
  city?: string | null;
  region?: string | null;
  country?: string | null;
  org?: string | null;
  lat?: number | null;
  lon?: number | null;
}

export interface VpnStatus {
  /** Incremented by the backend on every change; older statuses are ignored. */
  seq: number;
  phase: Phase;
  protocol?: string | null;
  iface?: string | null;
  server?: string | null;
  target?: ConnectTarget | null;
  connectedSince?: number | null;
  rxBytes: number;
  txBytes: number;
  rxRate: number;
  txRate: number;
  killswitch: boolean;
  blocked: boolean;
  progress?: string | null;
  lastError?: string | null;
  publicIp?: GeoInfo | null;
}

export interface Settings {
  protocol: "auto" | "wireguard" | "openvpn";
  transport: "udp" | "tcp";
  killSwitch: boolean;
  allowLan: boolean;
  autoConnect: boolean;
  autoConnectTarget: "best" | "last" | "selected";
  autoConnectDelay: number;
  autoReconnect: boolean;
  launchAtStartup: boolean;
  startMinimized: boolean;
  closeToTray: boolean;
  notifications: boolean;
  theme: "system" | "dark" | "light";
  systemTitlebar: boolean;
  wifiProtection: "off" | "connect";
  favorites: ConnectTarget[];
  recents: ConnectTarget[];
  lastTarget?: ConnectTarget | null;
  selectedTarget?: ConnectTarget | null;
  homeGeo?: GeoInfo | null;
  expanded: boolean;
  onboardingDone: boolean;
}

export interface AccountInfo {
  loggedIn: boolean;
  username?: string | null;
  deviceName?: string | null;
  configured: boolean;
}

export interface Environment {
  appVersion: string;
  cliInstalled: boolean;
  cliVersion?: string | null;
  bundledCliVersion?: string | null;
  cliUpdateAvailable: boolean;
  helperInstalled: boolean;
  helperOutdated: boolean;
  policyInstalled: boolean;
  openvpn: boolean;
  wireguard: boolean;
  nft: boolean;
  pkexec: boolean;
  isAppimage: boolean;
  payloadAvailable: boolean;
  homeOk: boolean;
  distro: string;
  needsSetup: boolean;
  missing: string[];
}

export interface Bootstrap {
  environment: Environment;
  account: AccountInfo;
  settings: Settings;
  status: VpnStatus;
  user: string;
  autostarted: boolean;
}

export interface Country {
  code: string;
  name: string;
}

export interface City {
  name: string;
  instances: number;
  load: number;
}

export interface Server {
  name: string;
  city: string;
  load: number;
}

export interface CityIndex {
  protocol: string;
  serverType: "traffic" | "torrent";
  /** Unix time in seconds; 0 when the index was never built. */
  updated: number;
  complete: boolean;
  countries: { code: string; cities: City[] }[];
  /** A newer index is being built; it arrives with the "city-index" event. */
  building: boolean;
}

export interface StreamingService {
  name: string;
  countryCode: string;
}

export interface OperationResult {
  ok: boolean;
  message?: string | null;
  log: string[];
}

export interface ProgressEvent {
  kind: "step" | "line";
  text: string;
}
