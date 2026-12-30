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
  status: VpnStatus | null;
  user: string;
  log: string[];
  toast: string | null;
  setToast: (t: string | null) => void;
  reload: () => Promise<void>;
  refreshEnv: () => Promise<Environment | null>;
  setAccount: (a: AccountInfo) => void;
  updateSettings: (patch: Partial<Settings>) => Promise<void>;
  connect: (target?: ConnectTarget | null) => Promise<void>;
  disconnect: () => Promise<void>;
  toggleConnection: () => Promise<void>;
  select: (target: ConnectTarget | null) => Promise<void>;
  selectAndConnect: (target: ConnectTarget) => Promise<void>;
  isFavorite: (target: ConnectTarget) => boolean;
  toggleFavorite: (target: ConnectTarget) => Promise<void>;
  unblock: () => Promise<void>;
}

const Ctx = createContext<Store | null>(null);

export function useStore(): Store {
  const s = useContext(Ctx);
  if (!s) throw new Error("store missing");
  return s;
}

export function StoreProvider({ children }: { children: ReactNode }) {
  const [ready, setReady] = useState(false);
  const [bootError, setBootError] = useState<string | null>(null);
  const [env, setEnv] = useState<Environment | null>(null);
  const [account, setAccount] = useState<AccountInfo | null>(null);
  const [settings, setSettings] = useState<Settings | null>(null);
  const [status, setStatus] = useState<VpnStatus | null>(null);
  const [user, setUser] = useState("");
  const [log, setLog] = useState<string[]>([]);
  const [toast, setToast] = useState<string | null>(null);
  const settingsRef = useRef<Settings | null>(null);
  settingsRef.current = settings;

  const reload = useCallback(async () => {
    try {
      const b = await api.bootstrap();
      setEnv(b.environment);
      setAccount(b.account);
      setSettings(b.settings);
      setStatus(b.status);
      setUser(b.user);
      setBootError(null);
    } catch (e) {
      setBootError(errorText(e));
    } finally {
      setReady(true);
    }
  }, []);

  useEffect(() => {
    reload();
    const subs = [
      on<VpnStatus>("vpn-status", (s) => setStatus(s)),
      on<string>("vpn-log", (line) => setLog((l) => [...l.slice(-300), line])),
    ];
    return () => {
      subs.forEach((p) => p.then((u) => u()));
    };
  }, [reload]);

  const refreshEnv = useCallback(async () => {
    try {
      const e = await api.environment();
      setEnv(e);
      return e;
    } catch {
      return null;
    }
  }, []);

  const updateSettings = useCallback(async (patch: Partial<Settings>) => {
    const current = settingsRef.current;
    if (current) setSettings({ ...current, ...patch });
    try {
      setSettings(await api.updateSettings(patch));
    } catch (e) {
      setToast(errorText(e));
    }
  }, []);

  const connect = useCallback(async (target?: ConnectTarget | null) => {
    try {
      setStatus(await api.connect(target));
    } catch (e) {
      setToast(errorText(e));
    }
  }, []);

  const disconnect = useCallback(async () => {
    try {
      setStatus(await api.disconnect());
    } catch (e) {
      setToast(errorText(e));
    }
  }, []);

  const toggleConnection = useCallback(async () => {
    const phase = status?.phase ?? "disconnected";
    if (phase === "disconnected") await connect(settingsRef.current?.selectedTarget ?? null);
    else if (phase === "connected" || phase === "connecting") await disconnect();
  }, [status?.phase, connect, disconnect]);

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

  const isFavorite = useCallback(
    (target: ConnectTarget) => !!settings?.favorites.some((f) => sameTarget(f, target)),
    [settings?.favorites],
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
      setStatus(await api.unblock());
    } catch (e) {
      setToast(errorText(e));
    }
  }, []);

  const value = useMemo<Store>(
    () => ({
      ready,
      bootError,
      env,
      account,
      settings,
      status,
      user,
      log,
      toast,
      setToast,
      reload,
      refreshEnv,
      setAccount,
      updateSettings,
      connect,
      disconnect,
      toggleConnection,
      select,
      selectAndConnect,
      isFavorite,
      toggleFavorite,
      unblock,
    }),
    [ready, bootError, env, account, settings, status, user, log, toast, reload, refreshEnv, updateSettings, connect, disconnect, toggleConnection, select, selectAndConnect, isFavorite, toggleFavorite, unblock],
  );

  return <Ctx.Provider value={value}>{children}</Ctx.Provider>;
}
