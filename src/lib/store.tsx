import { createContext, useCallback, useContext, useEffect, useMemo, useRef, useState, type ReactNode } from "react";
import { api, errorText, on } from "./api";
import { sameTarget } from "./format";
import type { AccountInfo, ConnectTarget, Environment, Settings, VpnStatus } from "./types";

export interface Store {
  ready: boolean;
  bootError: string | null;
  env: Environment | null;
  account: AccountInfo | null;
  settings: Settings | null;
  user: string;
  toast: string | null;
  setToast: (t: string | null) => void;
  getLog: () => string[];
  reload: () => Promise<void>;
  refreshEnv: () => Promise<Environment | null>;
  setAccount: (a: AccountInfo) => void;
  updateSettings: (patch: Partial<Settings>) => Promise<void>;
  connect: (target?: ConnectTarget | null) => Promise<void>;
  disconnect: () => Promise<void>;
  toggleConnection: () => Promise<void>;
  select: (target: ConnectTarget | null) => Promise<void>;
  selectAndConnect: (target: ConnectTarget) => Promise<void>;
  toggleFavorite: (target: ConnectTarget) => Promise<void>;
  unblock: () => Promise<void>;
}

// The status changes every second while connected: it has its own context so
// components that only need settings or actions do not re-render on each tick.
const Ctx = createContext<Store | null>(null);
const StatusCtx = createContext<VpnStatus | null>(null);

export function useStore(): Store {
  const s = useContext(Ctx);
  if (!s) throw new Error("store missing");
  return s;
}

export function useStatus(): VpnStatus | null {
  return useContext(StatusCtx);
}

/** Repeated connect/disconnect requests closer than this are ignored (double clicks). */
const REPEAT_GUARD_MS = 400;

export function StoreProvider({ children }: { children: ReactNode }) {
  const [ready, setReady] = useState(false);
  const [bootError, setBootError] = useState<string | null>(null);
  const [env, setEnv] = useState<Environment | null>(null);
  const [account, setAccount] = useState<AccountInfo | null>(null);
  const [settings, setSettings] = useState<Settings | null>(null);
  const [status, setStatus] = useState<VpnStatus | null>(null);
  const [user, setUser] = useState("");
  const [toast, setToast] = useState<string | null>(null);
  const settingsRef = useRef<Settings | null>(null);
  settingsRef.current = settings;
  const statusRef = useRef<VpnStatus | null>(null);
  const logRef = useRef<string[]>([]);
  const pending = useRef<{ patch: Partial<Settings> }[]>([]);
  const inflight = useRef({ connect: 0, disconnect: 0, last: 0 });

  const applyStatus = useCallback((s: VpnStatus | null | undefined) => {
    if (!s) return;
    const current = statusRef.current;
    if (current && (s.seq ?? 0) < (current.seq ?? 0)) return;
    statusRef.current = s;
    setStatus(s);
  }, []);

  // Settings from the backend, with the optimistic patches still in flight on top.
  const applySettings = useCallback((s: Settings) => {
    setSettings(pending.current.reduce<Settings>((acc, p) => ({ ...acc, ...p.patch }), s));
  }, []);

  const reload = useCallback(async () => {
    try {
      const b = await api.bootstrap();
      setEnv(b.environment);
      setAccount(b.account);
      applySettings(b.settings);
      applyStatus(b.status);
      setUser(b.user);
      setBootError(null);
    } catch (e) {
      setBootError(errorText(e));
    } finally {
      setReady(true);
    }
  }, [applySettings, applyStatus]);

  useEffect(() => {
    reload();
    const subs = [
      on<VpnStatus>("vpn-status", applyStatus),
      on<Settings>("settings-changed", applySettings),
      on<string>("vpn-log", (line) => {
        logRef.current = [...logRef.current.slice(-300), line];
      }),
    ];
    return () => {
      subs.forEach((p) => p.then((u) => u()));
    };
  }, [reload, applyStatus, applySettings]);

  const getLog = useCallback(() => logRef.current, []);

  const refreshEnv = useCallback(async () => {
    try {
      const e = await api.environment();
      setEnv(e);
      return e;
    } catch {
      return null;
    }
  }, []);

  const updateSettings = useCallback(
    async (patch: Partial<Settings>) => {
      const before = settingsRef.current;
      const entry = { patch };
      pending.current.push(entry);
      setSettings((s) => (s ? { ...s, ...patch } : s));
      const done = () => {
        pending.current = pending.current.filter((p) => p !== entry);
      };
      try {
        const saved = await api.updateSettings(patch);
        done();
        applySettings(saved);
      } catch (e) {
        done();
        setToast(errorText(e));
        try {
          applySettings(await api.settings());
        } catch {
          if (before) {
            const restore = Object.fromEntries(Object.keys(patch).map((k) => [k, before[k as keyof Settings]]));
            setSettings((s) => (s ? { ...s, ...restore } : s));
          }
        }
      }
    },
    [applySettings],
  );

  const guard = () => {
    const now = Date.now();
    if (now - inflight.current.last < REPEAT_GUARD_MS) return false;
    inflight.current.last = now;
    return true;
  };

  const connect = useCallback(
    async (target?: ConnectTarget | null) => {
      if (!guard()) return;
      inflight.current.connect++;
      try {
        applyStatus(await api.connect(target));
      } catch (e) {
        setToast(errorText(e));
      } finally {
        inflight.current.connect--;
      }
    },
    [applyStatus],
  );

  const disconnect = useCallback(async () => {
    if (!guard()) return;
    inflight.current.disconnect++;
    try {
      applyStatus(await api.disconnect());
    } catch (e) {
      setToast(errorText(e));
    } finally {
      inflight.current.disconnect--;
    }
  }, [applyStatus]);

  const toggleConnection = useCallback(async () => {
    const phase = statusRef.current?.phase ?? "disconnected";
    if (inflight.current.disconnect > 0) return;
    if (phase === "disconnected") {
      // A connect from this window that the backend has not reported yet.
      if (inflight.current.connect > 0) return;
      await connect(settingsRef.current?.selectedTarget ?? null);
    } else if (phase === "connected" || phase === "connecting") {
      await disconnect();
    }
  }, [connect, disconnect]);

  const select = useCallback(
    async (target: ConnectTarget | null) => {
      await updateSettings({ selectedTarget: target && target.kind !== "best" ? target : null });
    },
    [updateSettings],
  );

  const selectAndConnect = useCallback(
    async (target: ConnectTarget) => {
      await select(target);
      await connect(target.kind === "best" ? null : target);
    },
    [select, connect],
  );

  const toggleFavorite = useCallback(
    async (target: ConnectTarget) => {
      const favs = settingsRef.current?.favorites ?? [];
      const exists = favs.some((f) => sameTarget(f, target));
      await updateSettings({ favorites: exists ? favs.filter((f) => !sameTarget(f, target)) : [...favs, target] });
    },
    [updateSettings],
  );

  const unblock = useCallback(async () => {
    try {
      applyStatus(await api.unblock());
    } catch (e) {
      setToast(errorText(e));
    }
  }, [applyStatus]);

  const value = useMemo<Store>(
    () => ({
      ready,
      bootError,
      env,
      account,
      settings,
      user,
      toast,
      setToast,
      getLog,
      reload,
      refreshEnv,
      setAccount,
      updateSettings,
      connect,
      disconnect,
      toggleConnection,
      select,
      selectAndConnect,
      toggleFavorite,
      unblock,
    }),
    [ready, bootError, env, account, settings, user, toast, getLog, reload, refreshEnv, updateSettings, connect, disconnect, toggleConnection, select, selectAndConnect, toggleFavorite, unblock],
  );

  return (
    <Ctx.Provider value={value}>
      <StatusCtx.Provider value={status}>{children}</StatusCtx.Provider>
    </Ctx.Provider>
  );
}
