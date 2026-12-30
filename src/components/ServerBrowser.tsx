import { memo, useCallback, useEffect, useId, useMemo, useRef, useState, type KeyboardEvent, type MouseEvent, type ReactElement } from "react";
import { api, errorText } from "../lib/api";
import { useStatus, useStore } from "../lib/store";
import { distanceTo, formatDistance, homePoint, sameTarget, targetKey, targetSubtitle, targetTitle, titleCase } from "../lib/format";
import type { City, ConnectTarget, Country, Server, ServerType, StreamingService } from "../lib/types";
import type { SettingsSection } from "./Settings";
import { Flag, LoadBar, Spinner } from "./Common";
import { Icon } from "./Icons";

export type Category = "favorites" | "all" | "torrent" | "streaming";

const CATEGORIES: { id: Category; label: string; icon: keyof typeof Icon; title: string; description: string }[] = [
  {
    id: "favorites",
    label: "Favorites",
    icon: "Star",
    title: "Favorites",
    description: "Your favorite locations. Click the star next to any location to add it here.",
  },
  {
    id: "all",
    label: "All servers",
    icon: "Globe",
    title: "All servers",
    description: "Every single one of our CyberGhost VPN servers is here. Pick a country, then a city or a specific server.",
  },
  {
    id: "torrent",
    label: "For torrenting",
    icon: "Download",
    title: "For torrenting",
    description: "Servers optimized for P2P and torrent traffic.",
  },
  {
    id: "streaming",
    label: "For streaming",
    icon: "Tv",
    title: "For streaming",
    description: "Servers optimized to unblock your favorite streaming services in their home country.",
  },
];

type Drill =
  | { level: "root" }
  | { level: "cities"; serverType: ServerType; country: Country; service?: string }
  | { level: "servers"; serverType: ServerType; country: Country; city: City; service?: string };

interface RowModel {
  key: string;
  target: ConnectTarget;
  flag: string;
  title: string;
  subtitle?: string;
  distance?: number | null;
  load?: number;
  drill?: () => void;
}

/** Loads data for a request key; data and error are only exposed for the current key. */
function useLoader<T>(key: string, load: () => Promise<T>) {
  const [nonce, setNonce] = useState(0);
  const k = `${key}#${nonce}`;
  const [state, setState] = useState<{ k: string; data: T | null; error: string | null }>({ k: "", data: null, error: null });
  useEffect(() => {
    let alive = true;
    load().then(
      (data) => alive && setState({ k, data, error: null }),
      (e) => alive && setState({ k, data: null, error: errorText(e) }),
    );
    return () => {
      alive = false;
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [k]);
  const fresh = state.k === k;
  const retry = useCallback(() => setNonce((n) => n + 1), []);
  return { data: fresh ? state.data : null, error: fresh ? state.error : null, loading: !fresh, retry };
}

const same = (a?: string | null, b?: string | null) => (a ?? "").toLowerCase() === (b ?? "").toLowerCase();

/** The backend reports what it actually connected to (e.g. "Best" becomes a country and a city). */
function isConnectedRow(row: ConnectTarget, conn: ConnectTarget | null): boolean {
  if (!conn || row.kind === "best") return false;
  if (row.serverType !== conn.serverType || !same(row.service, conn.service) || !same(row.countryCode, conn.countryCode)) return false;
  if (row.city && !same(row.city, conn.city)) return false;
  if (row.server && !same(row.server, conn.server)) return false;
  return true;
}

const fromButton = (e: MouseEvent | KeyboardEvent) => !!(e.target as HTMLElement).closest("button");

const ServerRow = memo(function ServerRow({
  r,
  selected,
  connected,
  fav,
  tabbable,
  showDistance,
  showLoad,
  onSelect,
  onConnect,
  onToggleFavorite,
  onFocusRow,
}: {
  r: RowModel;
  selected: boolean;
  connected: boolean;
  fav: boolean;
  tabbable: boolean;
  showDistance: boolean;
  showLoad: boolean;
  onSelect: (r: RowModel) => void;
  onConnect: (r: RowModel) => void;
  onToggleFavorite: (r: RowModel) => void;
  onFocusRow: (key: string) => void;
}) {
  const label = [
    r.title,
    r.subtitle,
    showDistance && r.distance != null ? formatDistance(r.distance) : null,
    showLoad && r.load != null ? `load ${r.load}%` : null,
    connected ? "connected" : null,
    fav ? "favorite" : null,
  ]
    .filter(Boolean)
    .join(", ");
  return (
    <div
      role="option"
      aria-selected={selected}
      aria-label={label}
      tabIndex={tabbable ? 0 : -1}
      className={`row ${selected ? "selected" : ""} ${connected ? "connected" : ""}`}
      onClick={(e) => !fromButton(e) && onSelect(r)}
      onDoubleClick={(e) => !fromButton(e) && onConnect(r)}
      onFocus={() => onFocusRow(r.key)}
      title="Click to select, double-click to connect"
    >
      <Flag code={r.flag} size={32} />
      <div className="row-main">
        <span className="row-title">
          <span className="row-title-text" title={r.title}>
            {r.title}
          </span>
          {connected && <span className="conn-dot" title="Connected" />}
        </span>
        {r.subtitle && <span className="row-sub">{r.subtitle}</span>}
      </div>
      {showDistance && <span className="col-dist">{formatDistance(r.distance ?? null)}</span>}
      {showLoad && (
        <span className="col-load">
          {r.load != null && (
            <>
              <LoadBar value={r.load} /> <small>{r.load}%</small>
            </>
          )}
        </span>
      )}
      <span className="col-fav">
        <button
          className={`star ${fav ? "on" : ""}`}
          tabIndex={-1}
          onClick={() => onToggleFavorite(r)}
          aria-pressed={fav}
          aria-label={`Favorite: ${r.title}`}
          title={fav ? "Remove from favorites" : "Add to favorites"}
        >
          <Icon.Star size={18} filled={fav} />
        </button>
      </span>
      <button className="row-connect" tabIndex={-1} onClick={() => onConnect(r)} aria-label={`Connect to ${r.title}`} title="Connect">
        <Icon.Power size={15} strokeWidth={2.4} />
      </button>
      <span className="row-drill">
        {r.drill && (
          <button className="icon-btn" tabIndex={-1} onClick={r.drill} aria-label={`Show locations in ${r.title}`} title="Show locations">
            <Icon.Chevron size={16} />
          </button>
        )}
      </span>
    </div>
  );
});

export function ServerBrowser({
  category,
  onCategory,
  onOpenSettings,
}: {
  category: Category;
  onCategory: (c: Category) => void;
  onOpenSettings: (section: SettingsSection) => void;
}) {
  const store = useStore();
  const { settings, select, selectAndConnect, toggleFavorite, setToast } = store;
  const status = useStatus();
  const [search, setSearch] = useState("");
  const [drill, setDrill] = useState<Drill>({ level: "root" });
  const [sort, setSort] = useState<{ by: "name" | "distance" | "load"; asc: boolean }>({ by: "name", asc: true });
  const [refreshKey, setRefreshKey] = useState(0);
  const [activeKey, setActiveKey] = useState<string | null>(null);
  const listRef = useRef<HTMLDivElement>(null);
  const refocusList = useRef(false);
  const hintId = useId();
  const homeGeo = settings?.homeGeo;
  const home = useMemo(
    () => homePoint(homeGeo),
    // eslint-disable-next-line react-hooks/exhaustive-deps
    [homeGeo?.lat, homeGeo?.lon, homeGeo?.country],
  );
  const protocol = settings?.protocol;
  const favoritesJson = JSON.stringify(settings?.favorites ?? []);
  // eslint-disable-next-line react-hooks/exhaustive-deps
  const favorites = useMemo(() => settings?.favorites ?? [], [favoritesJson]);

  const [prevCategory, setPrevCategory] = useState(category);
  if (prevCategory !== category) {
    setPrevCategory(category);
    setDrill({ level: "root" });
    setSearch("");
  }

  const rootType: ServerType = category === "torrent" ? "torrent" : category === "streaming" ? "streaming" : "traffic";

  const root = useLoader<Country[] | StreamingService[] | null>(`${category}|${protocol}|${refreshKey}`, () => {
    if (category === "favorites") return Promise.resolve(null);
    if (category === "streaming") return api.streamingServices();
    return api.countries(rootType);
  });

  const sub = useLoader<City[] | Server[] | null>(`${drill.level === "root" ? "" : JSON.stringify(drill)}|${protocol}|${refreshKey}`, () => {
    if (drill.level === "cities") return api.cities(drill.serverType, drill.country.code, drill.service);
    if (drill.level === "servers") return api.servers(drill.serverType, drill.country.code, drill.city.name, drill.service);
    return Promise.resolve(null);
  });

  const countryNames = useMemo(() => {
    const m = new Map<string, string>();
    if (category !== "streaming" && category !== "favorites" && Array.isArray(root.data)) {
      for (const c of root.data as Country[]) m.set(c.code, c.name);
    }
    return m;
  }, [root.data, category]);

  const [allCountries, setAllCountries] = useState<Map<string, string>>(new Map());
  useEffect(() => {
    api
      .countries("traffic")
      .then((list) => setAllCountries(new Map(list.map((c) => [c.code, c.name]))))
      .catch(() => undefined);
  }, [protocol, refreshKey]);
  const nameOf = useCallback(
    (code: string) => countryNames.get(code) ?? allCountries.get(code) ?? code,
    [countryNames, allCountries],
  );

  const rows: RowModel[] = useMemo(() => {
    if (drill.level === "cities") {
      const list = (sub.data as City[] | null) ?? [];
      return list.map((c) => {
        const target: ConnectTarget = {
          kind: drill.service ? "service" : "city",
          serverType: drill.serverType,
          countryCode: drill.country.code,
          countryName: drill.country.name,
          city: titleCase(c.name),
          service: drill.service ?? null,
        };
        return {
          key: targetKey(target),
          target,
          flag: drill.country.code,
          title: titleCase(c.name),
          subtitle: `${c.instances} ${c.instances === 1 ? "server" : "servers"}`,
          load: c.load,
          drill: () => setDrill({ level: "servers", serverType: drill.serverType, country: drill.country, city: c, service: drill.service }),
        };
      });
    }
    if (drill.level === "servers") {
      const list = (sub.data as Server[] | null) ?? [];
      return list.map((s) => {
        const target: ConnectTarget = {
          kind: drill.service ? "service" : "server",
          serverType: drill.serverType,
          countryCode: drill.country.code,
          countryName: drill.country.name,
          city: titleCase(drill.city.name),
          server: s.name,
          service: drill.service ?? null,
        };
        return { key: targetKey(target), target, flag: drill.country.code, title: s.name, subtitle: titleCase(s.city || drill.city.name), load: s.load };
      });
    }
    if (category === "favorites") {
      return favorites.map((t) => ({
        key: targetKey(t),
        target: t,
        flag: t.countryCode ?? "",
        title: targetTitle(t),
        subtitle: targetSubtitle(t) ?? (t.serverType === "torrent" ? "Torrenting" : "All servers"),
        distance: distanceTo(t.countryCode, home),
        drill:
          t.kind === "country" && t.countryCode
            ? () =>
                setDrill({
                  level: "cities",
                  serverType: t.serverType,
                  country: { code: t.countryCode!, name: t.countryName ?? t.countryCode! },
                })
            : t.kind === "city" && t.countryCode && t.city
              ? () =>
                  setDrill({
                    level: "servers",
                    serverType: t.serverType,
                    country: { code: t.countryCode!, name: t.countryName ?? t.countryCode! },
                    city: { name: t.city!, instances: 0, load: 0 },
                  })
              : undefined,
      }));
    }
    if (category === "streaming") {
      const list = (root.data as StreamingService[] | null) ?? [];
      return list.map((s) => {
        const country = { code: s.countryCode, name: nameOf(s.countryCode) };
        const target: ConnectTarget = {
          kind: "service",
          serverType: "streaming",
          countryCode: s.countryCode,
          countryName: country.name,
          service: s.name,
        };
        return {
          key: targetKey(target),
          target,
          flag: s.countryCode,
          title: s.name,
          subtitle: country.name,
          distance: distanceTo(s.countryCode, home),
          drill: () => setDrill({ level: "cities", serverType: "streaming", country, service: s.name }),
        };
      });
    }
    const list = (root.data as Country[] | null) ?? [];
    return list.map((c) => {
      const target: ConnectTarget = { kind: "country", serverType: rootType, countryCode: c.code, countryName: c.name };
      return {
        key: targetKey(target),
        target,
        flag: c.code,
        title: c.name,
        distance: distanceTo(c.code, home),
        drill: () => setDrill({ level: "cities", serverType: rootType, country: c }),
      };
    });
  }, [drill, sub.data, root.data, category, favorites, home, rootType, nameOf]);

  // Distance only exists for the first level, load only below it.
  const sortBy =
    (drill.level === "root" && sort.by === "load") || (drill.level !== "root" && sort.by === "distance") ? "name" : sort.by;

  const filtered = useMemo(() => {
    const q = search.trim().toLowerCase();
    let list = q
      ? rows.filter((r) => [r.title, r.subtitle ?? "", r.target.countryCode ?? "", r.target.countryName ?? ""].some((s) => s.toLowerCase().includes(q)))
      : rows;
    const dir = sort.asc ? 1 : -1;
    list = [...list].sort((a, b) => {
      if (sortBy === "distance") return ((a.distance ?? 1e9) - (b.distance ?? 1e9)) * dir;
      if (sortBy === "load") return ((a.load ?? 0) - (b.load ?? 0)) * dir;
      // servers keep the natural order of the CLI (s9 before s10)
      if (drill.level === "servers") return 0;
      return a.title.localeCompare(b.title) * dir;
    });
    if (drill.level === "servers" && sortBy === "name" && !sort.asc) list.reverse();
    return list;
  }, [rows, search, sortBy, sort.asc, drill.level]);

  const loader = drill.level === "root" ? (category === "favorites" ? null : root) : sub;
  const loading = loader?.loading ?? false;
  const error = loader?.error ?? null;
  const retry = loader?.retry;
  const info = CATEGORIES.find((c) => c.id === category)!;

  const selected = settings?.selectedTarget;
  const connectedTarget = useMemo(
    () => (status?.phase === "connected" && status.target ? { ...status.target, server: status.target.server ?? status.server } : null),
    [status?.phase, status?.target, status?.server],
  );
  const favoriteKeys = useMemo(() => new Set(favorites.map(targetKey)), [favorites]);
  const showLoad = drill.level !== "root";
  const showDistance = drill.level === "root";

  const selectedKey = filtered.find((r) => sameTarget(r.target, selected))?.key;
  const tabbableKey = filtered.some((r) => r.key === activeKey) ? activeKey : selectedKey ?? filtered[0]?.key;

  const headerTitle =
    drill.level === "root" ? info.title : drill.level === "cities" ? drill.service ?? drill.country.name : titleCase(drill.city.name);
  const back = () => {
    if (drill.level === "servers") {
      if (category === "favorites" && favorites.some((f) => f.kind === "city" && f.city?.toLowerCase() === drill.city.name.toLowerCase())) {
        setDrill({ level: "root" });
      } else {
        setDrill({ level: "cities", serverType: drill.serverType, country: drill.country, service: drill.service });
      }
    } else setDrill({ level: "root" });
  };

  const changeSort = (by: "name" | "distance" | "load") => setSort((s) => ({ by, asc: sortBy === by ? !s.asc : true }));
  const arrow = (by: string) =>
    sortBy === by ? (
      <>
        <Icon.Chevron dir={sort.asc ? "up" : "down"} size={12} />
        <span className="sr-only">{sort.asc ? ", sorted ascending" : ", sorted descending"}</span>
      </>
    ) : null;

  const onSelect = useCallback((r: RowModel) => void select(r.target), [select]);
  const onConnect = useCallback((r: RowModel) => void selectAndConnect(r.target), [selectAndConnect]);
  const onToggleFavorite = useCallback((r: RowModel) => void toggleFavorite(r.target), [toggleFavorite]);
  const onFocusRow = useCallback((key: string) => setActiveKey(key), []);

  // After drilling in or out with the keyboard, put the focus back into the new list.
  useEffect(() => {
    if (!refocusList.current || filtered.length === 0) return;
    refocusList.current = false;
    listRef.current?.querySelector<HTMLElement>('[role="option"][tabindex="0"]')?.focus();
  }, [filtered]);

  const onListKey = (e: KeyboardEvent<HTMLDivElement>) => {
    const options = Array.from(listRef.current?.querySelectorAll<HTMLElement>('[role="option"]') ?? []);
    const i = options.findIndex((o) => o.contains(document.activeElement));
    const r = filtered[i];
    if (!r) return;
    if (fromButton(e) && (e.key === "Enter" || e.key === " ")) return;
    const page = Math.max(1, Math.floor((listRef.current?.parentElement?.clientHeight ?? 540) / 54) - 1);
    let next = -1;
    switch (e.key) {
      case "ArrowDown":
        next = Math.min(i + 1, options.length - 1);
        break;
      case "ArrowUp":
        next = Math.max(i - 1, 0);
        break;
      case "PageDown":
        next = Math.min(i + page, options.length - 1);
        break;
      case "PageUp":
        next = Math.max(i - page, 0);
        break;
      case "Home":
        next = 0;
        break;
      case "End":
        next = options.length - 1;
        break;
      case " ":
        onSelect(r);
        break;
      case "Enter":
        onConnect(r);
        break;
      case "ArrowRight":
        if (!r.drill) return;
        refocusList.current = true;
        r.drill();
        break;
      case "ArrowLeft":
      case "Backspace":
        if (drill.level === "root") return;
        refocusList.current = true;
        back();
        break;
      case "f":
      case "F":
        onToggleFavorite(r);
        break;
      default:
        return;
    }
    e.preventDefault();
    const target = filtered[next];
    if (target) {
      setActiveKey(target.key);
      options[next]?.focus();
    }
  };

  const refresh = async () => {
    try {
      await api.refreshLists();
    } catch (e) {
      setToast(errorText(e));
    }
    setRefreshKey((k) => k + 1);
  };

  return (
    <div className="browser">
      <nav className="categories" aria-label="Server categories">
        <div className="categories-head">
          <h2>CyberGhost VPN</h2>
          <label className="search">
            <input
              placeholder="Search"
              value={search}
              onChange={(e) => setSearch(e.target.value)}
              spellCheck={false}
              aria-label="Search locations"
            />
            <Icon.Search size={16} />
          </label>
        </div>
        <div className="categories-list">
          {CATEGORIES.map((c) => {
            const I = Icon[c.icon] as (p: { size?: number }) => ReactElement;
            return (
              <button
                key={c.id}
                className={`category ${category === c.id ? "active" : ""}`}
                onClick={() => onCategory(c.id)}
                aria-current={category === c.id ? "page" : undefined}
              >
                <I size={18} />
                <span>{c.label}</span>
                {c.id === "favorites" && <span className="count">{favorites.length}</span>}
              </button>
            );
          })}
          <div className="categories-sep" />
          <button className="category" onClick={() => onOpenSettings("privacy")}>
            <Icon.Shield size={18} />
            <span>Privacy settings</span>
          </button>
          <button className="category" onClick={() => onOpenSettings("rules")}>
            <Icon.Wand size={18} />
            <span>Smart rules</span>
          </button>
        </div>
      </nav>

      <div className="list-panel">
        <div className="list-head">
          {drill.level !== "root" && (
            <button className="back" onClick={back}>
              <Icon.Chevron dir="left" size={16} />
              {drill.level === "servers" ? drill.service ?? drill.country.name : info.title}
            </button>
          )}
          <div className="list-title-row">
            {drill.level !== "root" && <Flag code={drill.country.code} size={30} />}
            <h2>{headerTitle}</h2>
            <button className="icon-btn" title="Refresh" aria-label="Refresh the server lists" onClick={refresh}>
              <Icon.Refresh size={16} />
            </button>
          </div>
          <p className="list-desc">
            {drill.level === "root"
              ? info.description
              : drill.level === "cities"
                ? `Choose a city${drill.service ? ` optimized for ${drill.service}` : ""}, or connect to the country to let CyberGhost pick one.`
                : "Pick a specific server. The load shows how busy each server is right now."}
          </p>
          {drill.level !== "root" && (
            <div className="list-actions">
              <button
                className="btn small primary"
                onClick={() =>
                  store.selectAndConnect(
                    drill.level === "cities"
                      ? {
                          kind: drill.service ? "service" : "country",
                          serverType: drill.serverType,
                          countryCode: drill.country.code,
                          countryName: drill.country.name,
                          service: drill.service ?? null,
                        }
                      : {
                          kind: drill.service ? "service" : "city",
                          serverType: drill.serverType,
                          countryCode: drill.country.code,
                          countryName: drill.country.name,
                          city: titleCase(drill.city.name),
                          service: drill.service ?? null,
                        },
                  )
                }
              >
                <Icon.Power size={14} /> Connect to {drill.level === "cities" ? drill.service ?? drill.country.name : titleCase(drill.city.name)}
              </button>
            </div>
          )}
        </div>

        <div className="list-columns">
          <span className="col-name">
            <button className={sortBy === "name" ? "sorted" : ""} onClick={() => changeSort("name")}>
              Name {arrow("name")}
            </button>
          </span>
          {showDistance && (
            <button className={`col-dist ${sortBy === "distance" ? "sorted" : ""}`} onClick={() => changeSort("distance")}>
              Distance {arrow("distance")}
            </button>
          )}
          {showLoad && (
            <button className={`col-load ${sortBy === "load" ? "sorted" : ""}`} onClick={() => changeSort("load")}>
              Load {arrow("load")}
            </button>
          )}
          <span className="col-fav">
            <span className="col-label-long">Favorite</span>
            <span className="col-label-short" title="Favorite">
              <Icon.Star size={13} />
            </span>
          </span>
        </div>

        <div className="rows">
          {loading && (
            <div className="list-state" role="status">
              <Spinner /> Loading locations…
            </div>
          )}
          {error && (
            <div className="list-state error" role="alert">
              <Icon.Alert size={18} />
              <span>{error}</span>
              <button className="btn small ghost" onClick={retry}>
                Retry
              </button>
            </div>
          )}
          {!loading && !error && filtered.length === 0 && (
            <div className="list-state">
              {category === "favorites" && drill.level === "root"
                ? "No favorites yet. Use the star next to a location to add it."
                : search
                  ? `No results for “${search}”.`
                  : "Nothing to show here."}
            </div>
          )}
          {filtered.length > 0 && (
            <div role="listbox" aria-label={headerTitle} aria-describedby={hintId} ref={listRef} onKeyDown={onListKey}>
              {filtered.map((r) => (
                <ServerRow
                  key={r.key}
                  r={r}
                  selected={r.key === selectedKey}
                  connected={isConnectedRow(r.target, connectedTarget)}
                  fav={favoriteKeys.has(r.key)}
                  tabbable={r.key === tabbableKey}
                  showDistance={showDistance}
                  showLoad={showLoad}
                  onSelect={onSelect}
                  onConnect={onConnect}
                  onToggleFavorite={onToggleFavorite}
                  onFocusRow={onFocusRow}
                />
              ))}
            </div>
          )}
          <span id={hintId} className="sr-only">
            Arrow keys move, Space selects, Enter connects, F adds or removes a favorite, Right arrow shows the cities or servers, Left
            arrow goes back.
          </span>
        </div>
      </div>
    </div>
  );
}
