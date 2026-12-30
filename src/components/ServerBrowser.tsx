import { useCallback, useEffect, useMemo, useState, type ReactElement } from "react";
import { api, errorText } from "../lib/api";
import { useStore } from "../lib/store";
import { distanceTo, formatDistance, homePoint, sameTarget, targetKey, targetSubtitle, targetTitle, titleCase } from "../lib/format";
import type { City, ConnectTarget, Country, Server, ServerType, StreamingService } from "../lib/types";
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

function useLoader<T>(load: () => Promise<T>, deps: unknown[]) {
  const [data, setData] = useState<T | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [loading, setLoading] = useState(false);
  const [nonce, setNonce] = useState(0);
  useEffect(() => {
    let alive = true;
    setLoading(true);
    setError(null);
    load()
      .then((d) => alive && setData(d))
      .catch((e) => alive && setError(errorText(e)))
      .finally(() => alive && setLoading(false));
    return () => {
      alive = false;
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [...deps, nonce]);
  return { data, error, loading, retry: () => setNonce((n) => n + 1) };
}

export function ServerBrowser({
  category,
  onCategory,
  onOpenSettings,
}: {
  category: Category;
  onCategory: (c: Category) => void;
  onOpenSettings: (section: string) => void;
}) {
  const store = useStore();
  const { settings, status } = store;
  const [search, setSearch] = useState("");
  const [drill, setDrill] = useState<Drill>({ level: "root" });
  const [sort, setSort] = useState<{ by: "name" | "distance" | "load"; asc: boolean }>({ by: "name", asc: true });
  const [refreshKey, setRefreshKey] = useState(0);
  const home = homePoint(settings?.homeGeo ?? null);
  const protocol = settings?.protocol;

  useEffect(() => {
    setDrill({ level: "root" });
    setSearch("");
  }, [category]);

  useEffect(() => {
    setSort((s) => ({ ...s, by: drill.level === "root" ? (s.by === "load" ? "name" : s.by) : s.by === "distance" ? "name" : s.by }));
  }, [drill.level]);

  const rootType: ServerType = category === "torrent" ? "torrent" : category === "streaming" ? "streaming" : "traffic";

  const root = useLoader<Country[] | StreamingService[] | null>(
    () => {
      if (category === "favorites") return Promise.resolve(null);
      if (category === "streaming") return api.streamingServices();
      return api.countries(rootType);
    },
    [category, protocol, refreshKey],
  );

  const sub = useLoader<City[] | Server[] | null>(
    () => {
      if (drill.level === "cities") return api.cities(drill.serverType, drill.country.code, drill.service);
      if (drill.level === "servers") return api.servers(drill.serverType, drill.country.code, drill.city.name, drill.service);
      return Promise.resolve(null);
    },
    [drill.level === "root" ? "" : JSON.stringify(drill), protocol, refreshKey],
  );

  const countryNames = useMemo(() => {
    const m = new Map<string, string>();
    if (category !== "streaming" && Array.isArray(root.data)) {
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
  }, [protocol]);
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
      return (settings?.favorites ?? []).map((t) => ({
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
  }, [drill, sub.data, root.data, category, settings?.favorites, home, rootType, nameOf]);

  const filtered = useMemo(() => {
    const q = search.trim().toLowerCase();
    let list = q
      ? rows.filter((r) => [r.title, r.subtitle ?? "", r.target.countryCode ?? "", r.target.countryName ?? ""].some((s) => s.toLowerCase().includes(q)))
      : rows;
    const dir = sort.asc ? 1 : -1;
    list = [...list].sort((a, b) => {
      if (sort.by === "distance") return ((a.distance ?? 1e9) - (b.distance ?? 1e9)) * dir;
      if (sort.by === "load") return ((a.load ?? 0) - (b.load ?? 0)) * dir;
      // servers keep the natural order of the CLI (s9 before s10)
      if (drill.level === "servers") return 0;
      return a.title.localeCompare(b.title) * dir;
    });
    if (drill.level === "servers" && sort.by === "name" && !sort.asc) list.reverse();
    return list;
  }, [rows, search, sort, drill.level]);

  const loading = drill.level === "root" ? root.loading : sub.loading;
  const error = drill.level === "root" ? (category === "favorites" ? null : root.error) : sub.error;
  const retry = drill.level === "root" ? root.retry : sub.retry;
  const info = CATEGORIES.find((c) => c.id === category)!;

  const selected = settings?.selectedTarget;
  const connectedTarget = status?.phase === "connected" ? status.target : null;
  const showLoad = drill.level !== "root";
  const showDistance = drill.level === "root";

  const headerTitle =
    drill.level === "root" ? info.title : drill.level === "cities" ? drill.service ?? drill.country.name : titleCase(drill.city.name);
  const back = () => {
    if (drill.level === "servers") {
      if (category === "favorites" && settings?.favorites.some((f) => f.kind === "city" && f.city?.toLowerCase() === drill.city.name.toLowerCase())) {
        setDrill({ level: "root" });
      } else {
        setDrill({ level: "cities", serverType: drill.serverType, country: drill.country, service: drill.service });
      }
    } else setDrill({ level: "root" });
  };

  const sortBy = (by: "name" | "distance" | "load") => setSort((s) => ({ by, asc: s.by === by ? !s.asc : true }));
  const arrow = (by: string) => (sort.by === by ? <Icon.Chevron dir={sort.asc ? "up" : "down"} size={12} /> : null);

  const onSelect = (r: RowModel) => store.select(r.target);
  const onConnect = (r: RowModel) => store.selectAndConnect(r.target);

  return (
    <div className="browser">
      <nav className="categories">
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
              <button key={c.id} className={`category ${category === c.id ? "active" : ""}`} onClick={() => onCategory(c.id)}>
                <I size={18} />
                <span>{c.label}</span>
                {c.id === "favorites" && <span className="count">{settings?.favorites.length ?? 0}</span>}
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
            <button
              className="icon-btn"
              title="Refresh"
              onClick={async () => {
                await api.refreshLists();
                setRefreshKey((k) => k + 1);
              }}
            >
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
            <button className={sort.by === "name" ? "sorted" : ""} onClick={() => sortBy("name")}>
              Name {arrow("name")}
            </button>
          </span>
          {showDistance && (
            <button className={`col-dist ${sort.by === "distance" ? "sorted" : ""}`} onClick={() => sortBy("distance")}>
              Distance {arrow("distance")}
            </button>
          )}
          {showLoad && (
            <button className={`col-load ${sort.by === "load" ? "sorted" : ""}`} onClick={() => sortBy("load")}>
              Load {arrow("load")}
            </button>
          )}
          <span className="col-fav">Favorite</span>
        </div>

        <div className="rows" role="list">
          {loading && rows.length === 0 && (
            <div className="list-state">
              <Spinner /> Loading locations…
            </div>
          )}
          {error && (
            <div className="list-state error">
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
          {filtered.map((r) => {
            const isSel = sameTarget(r.target, selected);
            const isConn = sameTarget(r.target, connectedTarget) || (!!connectedTarget?.server && r.target.server === connectedTarget.server);
            const fav = store.isFavorite(r.target);
            return (
              <div
                key={r.key}
                role="listitem"
                className={`row ${isSel ? "selected" : ""} ${isConn ? "connected" : ""}`}
                onClick={() => onSelect(r)}
                onDoubleClick={() => onConnect(r)}
                title="Click to select, double-click to connect"
              >
                <Flag code={r.flag} size={32} />
                <div className="row-main">
                  <span className="row-title">
                    {r.title}
                    {isConn && <span className="conn-dot" title="Connected" />}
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
                    onClick={(e) => {
                      e.stopPropagation();
                      store.toggleFavorite(r.target);
                    }}
                    aria-label={fav ? "Remove from favorites" : "Add to favorites"}
                  >
                    <Icon.Star size={18} filled={fav} />
                  </button>
                </span>
                <button
                  className="row-connect"
                  onClick={(e) => {
                    e.stopPropagation();
                    onConnect(r);
                  }}
                  aria-label={`Connect to ${r.title}`}
                  title="Connect"
                >
                  <Icon.Power size={15} strokeWidth={2.4} />
                </button>
                <span className="row-drill">
                  {r.drill && (
                    <button
                      className="icon-btn"
                      onClick={(e) => {
                        e.stopPropagation();
                        r.drill!();
                      }}
                      aria-label={`Show locations in ${r.title}`}
                    >
                      <Icon.Chevron size={16} />
                    </button>
                  )}
                </span>
              </div>
            );
          })}
        </div>
      </div>
    </div>
  );
}
