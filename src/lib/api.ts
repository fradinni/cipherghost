import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import { openUrl } from "@tauri-apps/plugin-opener";
import type {
  AccountInfo,
  Bootstrap,
  City,
  ConnectTarget,
  Country,
  Environment,
  OperationResult,
  ProgressEvent,
  Server,
  ServerType,
  Settings,
  StreamingService,
  VpnStatus,
} from "./types";

export const api = {
  bootstrap: () => invoke<Bootstrap>("bootstrap"),
  environment: () => invoke<Environment>("get_environment"),
  account: () => invoke<AccountInfo>("get_account"),
  runSystemSetup: () => invoke<OperationResult>("run_system_setup"),
  runSystemUninstall: () => invoke<OperationResult>("run_system_uninstall"),
  login: (username: string, password: string) => invoke<AccountInfo>("login", { username, password }),
  logout: () => invoke<AccountInfo>("logout"),
  countries: (serverType: ServerType) => invoke<Country[]>("list_countries", { serverType }),
  streamingServices: () => invoke<StreamingService[]>("list_streaming_services"),
  cities: (serverType: ServerType, countryCode: string, service?: string | null) =>
    invoke<City[]>("list_cities", { serverType, countryCode, service: service ?? null }),
  servers: (serverType: ServerType, countryCode: string, city: string, service?: string | null) =>
    invoke<Server[]>("list_servers", { serverType, countryCode, city, service: service ?? null }),
  refreshLists: () => invoke<void>("refresh_lists"),
  connect: (target?: ConnectTarget | null) => invoke<VpnStatus>("connect", { target: target ?? null }),
  disconnect: () => invoke<VpnStatus>("disconnect"),
  unblock: () => invoke<VpnStatus>("unblock_killswitch"),
  status: () => invoke<VpnStatus>("get_status"),
  refreshIp: () => invoke<VpnStatus>("refresh_ip"),
  settings: () => invoke<Settings>("get_settings"),
  updateSettings: (patch: Partial<Settings>) => invoke<Settings>("update_settings", { patch }),
  setWindowMode: (expanded: boolean) => invoke<void>("set_window_mode", { expanded }),
  logs: () => invoke<{ openvpn: string }>("get_logs"),
  quit: (disconnect: boolean) => invoke<void>("quit_app", { disconnect }),
  hideWindow: () => invoke<void>("hide_window"),
  open: (url: string) => openUrl(url).catch(() => undefined),
};

export function on<T>(event: string, handler: (payload: T) => void): Promise<UnlistenFn> {
  return listen<T>(event, (e) => handler(e.payload));
}

export type { ProgressEvent };

export function errorText(e: unknown): string {
  if (typeof e === "string") return e;
  if (e && typeof e === "object" && "message" in e) return String((e as { message: unknown }).message);
  return String(e);
}

export const LINKS = {
  account: "https://my.cyberghostvpn.com/",
  forgot: "https://my.cyberghostvpn.com/",
  signup: "https://www.cyberghostvpn.com/",
  support: "https://support.cyberghostvpn.com/",
};
