import coords from "../data/country-coords.json";
import type { ConnectTarget, GeoInfo } from "./types";

const COORDS = coords as unknown as Record<string, [number, number]>;

export function formatBytes(n: number): string {
  if (!Number.isFinite(n) || n <= 0) return "0 B";
  const units = ["B", "KB", "MB", "GB", "TB"];
  let i = 0;
  let v = n;
  while (v >= 1024 && i < units.length - 1) {
    v /= 1024;
    i++;
  }
  return `${v >= 100 || i === 0 ? Math.round(v) : v.toFixed(1)} ${units[i]}`;
}

export function formatRate(n: number): string {
  return `${formatBytes(n)}/s`;
}

export function formatDuration(ms: number): string {
  const total = Math.max(0, Math.floor(ms / 1000));
  const h = Math.floor(total / 3600);
  const m = Math.floor((total % 3600) / 60);
  const s = total % 60;
  return [h, m, s].map((x) => String(x).padStart(2, "0")).join(":");
}

export function protocolLabel(p?: string | null): string {
  if (p === "wireguard") return "WireGuard®";
  if (p === "openvpn") return "OpenVPN";
  return "—";
}

function haversine(a: [number, number], b: [number, number]): number {
  const toRad = (d: number) => (d * Math.PI) / 180;
  const dLat = toRad(b[0] - a[0]);
  const dLon = toRad(b[1] - a[1]);
  const h = Math.sin(dLat / 2) ** 2 + Math.cos(toRad(a[0])) * Math.cos(toRad(b[0])) * Math.sin(dLon / 2) ** 2;
  return 2 * 6371 * Math.asin(Math.sqrt(h));
}

export function homePoint(geo?: GeoInfo | null): [number, number] | null {
  if (!geo) return null;
  if (geo.lat != null && geo.lon != null) return [geo.lat, geo.lon];
  return (geo.country && COORDS[geo.country.toUpperCase()]) || null;
}

export function distanceTo(code: string | null | undefined, home: [number, number] | null): number | null {
  if (!code || !home) return null;
  const c = COORDS[code.toUpperCase()];
  if (!c) return null;
  return haversine(home, c);
}

export function formatDistance(km: number | null): string {
  if (km == null) return "—";
  return `${Math.round(km).toLocaleString("en-US")} km`;
}

export function targetKey(t?: ConnectTarget | null): string {
  if (!t || t.kind === "best") return "best";
  return [t.kind, t.serverType, t.countryCode ?? "", t.city ?? "", t.server ?? "", t.service ?? ""]
    .join("|")
    .toLowerCase();
}

export function targetTitle(t?: ConnectTarget | null): string {
  if (!t || t.kind === "best") return "Best location";
  if (t.service) return t.service;
  if (t.server) return t.server;
  if (t.city) return t.city;
  return t.countryName || t.countryCode || "Location";
}

export function targetSubtitle(t?: ConnectTarget | null): string | null {
  if (!t || t.kind === "best") return null;
  const country = t.countryName || t.countryCode || "";
  if (t.service) return t.city ? `${t.city}, ${country}` : country;
  if (t.server) return [t.city, country].filter(Boolean).join(", ");
  if (t.city) return country;
  if (t.serverType === "torrent") return "Torrenting";
  return null;
}

export function sameTarget(a?: ConnectTarget | null, b?: ConnectTarget | null): boolean {
  return targetKey(a) === targetKey(b);
}

/** One line for a target: "Paris, France", "Netflix US", "Best location". */
export function targetLabel(t?: ConnectTarget | null): string {
  if (t?.city && t.kind !== "server" && !t.service) return `${t.city}, ${t.countryName ?? t.countryCode}`;
  return targetTitle(t);
}

export function titleCase(s: string): string {
  return s.replace(/\b\p{L}/gu, (c) => c.toUpperCase());
}

const TIPS = [
  "Kill switch blocks all internet traffic if the VPN drops unexpectedly. Turn it on in Privacy settings.",
  "Use the star next to any location to add it to your favorites.",
  "WireGuard® is usually the fastest protocol. Switch to OpenVPN TCP on restrictive networks.",
  "Smart rules can connect the VPN automatically when you launch the app or join an unsecured Wi-Fi.",
  "Streaming servers are optimized to unblock a specific service in a specific country.",
  "Close the window and CipherGhost keeps protecting you from the system tray.",
  "Torrenting servers are optimized for P2P traffic.",
];

export function randomTip(): string {
  return TIPS[Math.floor(Math.random() * TIPS.length)] ?? TIPS[0]!;
}
