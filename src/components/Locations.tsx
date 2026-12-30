import { memo, useCallback, useEffect, useMemo, useRef, useState, type KeyboardEvent, type MouseEvent } from "react";
import { api, errorText, on } from "../lib/api";
import { useStatus, useStore } from "../lib/store";
import { distanceTo, formatDistance, homePoint, targetKey, targetSubtitle, targetTitle, titleCase } from "../lib/format";
import type { City, CityIndex, ConnectTarget, Country, Server, ServerType, StreamingService } from "../lib/types";
import { Flag, LoadBar, Spinner } from "./Common";
import { Ghost, Icon } from "./Icons";

export type Tab = "all" | "favorites" | "torrent" | "streaming";
type Sort = "name" | "distance" | "load";

const TABS: { id: Tab; label: string; hint: string }[] = [
  { id: "all", label: "All", hint: "Open a country to pick a city or a server." },
  { id: "favorites", label: "Favorites", hint: "Your starred locations." },
  { id: "torrent", label: "P2P", hint: "Servers that allow torrent and P2P traffic." },
  { id: "streaming", label: "Streaming", hint: "Each service is unblocked from its home country." },
];

interface Node {
  /** Unique in the tree: the path of target keys from the root. */
  key: string;
  parentKey: string | null;
  depth: number;
  target: ConnectTarget;
  flag: string;
  title: string;
  meta?: string;
  load?: number;
  distance?: number | null;
}

type Row =
  | { type: "node"; node: Node; expandable: boolean; expanded: boolean }
  | { type: "state"; key: string; depth: number; state: "loading" | "error"; error?: string; retry?: () => void }
  | { type: "group"; key: string; label: string };

type Loaded<T> = { status: "loading" } | { status: "error"; error: string } | { status: "ok"; data: T };
type IndexType = "traffic" | "torrent";
interface CountryStats {
  cities: City[];
  load: number;
  servers: number;
}

/** Average load of a country, weighted by the number of servers of each city. */
function statsOf(cities: City[]): CountryStats {
  const servers = cities.reduce((n, c) => n + c.instances, 0);
  const load = servers > 0 ? cities.reduce((n, c) => n + c.load * c.instances, 0) / servers : cities.reduce((n, c) => n + c.load, 0) / (cities.length || 1);
  return { cities, load: Math.round(load), servers };
}

const same = (a?: string | null, b?: string | null) => (a ?? "").toLowerCase() === (b ?? "").toLowerCase();

/** The backend reports what it actually connected to (e.g. "Best" becomes a country and a city). */
function isConnected(row: ConnectTarget, conn: ConnectTarget | null): boolean {
  if (!conn || row.kind === "best") return false;
  if (row.serverType !== conn.serverType || !same(row.service, conn.service) || !same(row.countryCode, conn.countryCode)) return false;
  if (row.city && !same(row.city, conn.city)) return false;
  if (row.server && !same(row.server, conn.server)) return false;
  return true;
}

const expandable = (t: ConnectTarget) => !!t.countryCode && !t.server;
const childKey = (t: ConnectTarget) => [t.serverType, t.service ?? "", t.countryCode ?? "", (t.city ?? "").toLowerCase()].join("|");

function cityNode(parent: Node | null, base: ConnectTarget, c: City): Node {
  const target: ConnectTarget = {
    kind: base.service ? "service" : "city",
    serverType: base.serverType,
    countryCode: base.countryCode,
    countryName: base.countryName,
    city: titleCase(c.name),
    service: base.service ?? null,
  };
  return {
    key: `${parent?.key ?? "search"}>${targetKey(target)}`,
    parentKey: parent?.key ?? null,
    depth: parent ? parent.depth + 1 : 0,
    target,
    flag: base.countryCode ?? "",
    title: titleCase(c.name),
    meta: parent ? `${c.instances} ${c.instances === 1 ? "server" : "servers"}` : `${base.countryName ?? base.countryCode} · ${c.instances} servers`,
    load: c.load,
  };
}

function serverNode(parent: Node, s: Server): Node {
  const target: ConnectTarget = { ...parent.target, kind: parent.target.service ? "service" : "server", server: s.name };
  return { key: `${parent.key}>${targetKey(target)}`, parentKey: parent.key, depth: parent.depth + 1, target, flag: parent.flag, title: s.name, load: s.load };
}

const fromButton = (e: MouseEvent | KeyboardEvent) => !!(e.target as HTMLElement).closest("button");

const TreeRow = memo(function TreeRow({
  node,
  canExpand,
  expanded,
  connected,
  fav,
  tabbable,
  onToggle,
  onConnect,
  onFavorite,
  onFocusRow,
}: {
  node: Node;
  canExpand: boolean;
  expanded: boolean;
  connected: boolean;
  fav: boolean;
  tabbable: boolean;
  onToggle: (n: Node) => void;
  onConnect: (n: Node) => void;
  onFavorite: (n: Node) => void;
  onFocusRow: (key: string) => void;
}) {
  const label = [node.title, node.meta, node.load != null ? `load ${node.load}%` : null, connected ? "connected" : null, fav ? "favorite" : null]
    .filter(Boolean)
    .join(", ");
  return (
    <div
      role="treeitem"
      aria-level={node.depth + 1}
      aria-expanded={canExpand ? expanded : undefined}
      aria-selected={connected}
      aria-label={label}
      tabIndex={tabbable ? 0 : -1}
      data-key={node.key}
      className={`trow ${connected ? "connected" : ""} ${expanded ? "open" : ""}`}
      style={{ ["--depth" as string]: node.depth }}
      onClick={(e) => !fromButton(e) && canExpand && onToggle(node)}
      onDoubleClick={(e) => !fromButton(e) && onConnect(node)}
      onFocus={() => onFocusRow(node.key)}
    >
      <span className="trow-toggle" aria-hidden="true">
        {canExpand && <Icon.Chevron dir={expanded ? "down" : "right"} size={14} />}
      </span>
      <Flag code={node.flag} size={node.depth === 0 ? 28 : 22} />
      <div className="trow-main">
        <span className="trow-title">
          <span className="trow-title-text">{node.title}</span>
          {connected && <span className="tag-connected">Connected</span>}
        </span>
        {node.meta && <span className="trow-meta">{node.meta}</span>}
      </div>
      {node.load != null && (
        <span className="trow-load" title={`${node.load}% load`}>
          <LoadBar value={node.load} />
          <small>{node.load}%</small>
        </span>
      )}
      <button
        className={`star ${fav ? "on" : ""}`}
        tabIndex={-1}
        onClick={() => onFavorite(node)}
        aria-pressed={fav}
        aria-label={`Favorite: ${node.title}`}
        title={fav ? "Remove from favorites (F)" : "Add to favorites (F)"}
      >
        <Icon.Star size={17} filled={fav} />
      </button>
      {!connected && (
        <button className="trow-connect" tabIndex={-1} onClick={() => onConnect(node)} aria-label={`Connect to ${node.title}`} title="Connect (Enter)">
          <Icon.Power size={14} strokeWidth={2.4} />
          <span>Connect</span>
        </button>
      )}
    </div>
  );
});

export function Locations({ tab, onTab, onBack, focusSearch }: { tab: Tab; onTab: (t: Tab) => void; onBack?: () => void; focusSearch: number }) {
  const store = useStore();
  const { settings, selectAndConnect, toggleFavorite, setToast } = store;
  const status = useStatus();
  const [query, setQuery] = useState("");
  const [sort, setSort] = useState<Sort>("name");
  const [expanded, setExpanded] = useState<Set<string>>(new Set());
  const [lists, setLists] = useState<Partial<Record<"traffic" | "torrent" | "streaming", Loaded<Country[] | StreamingService[]>>>>({});
  const [children, setChildren] = useState<Record<string, Loaded<City[] | Server[]>>>({});
  const [activeKey, setActiveKey] = useState<string | null>(null);
  const [indexes, setIndexes] = useState<Partial<Record<IndexType, CityIndex>>>({});
  const [generation, setGeneration] = useState(0);
  const treeRef = useRef<HTMLDivElement>(null);
  const searchRef = useRef<HTMLInputElement>(null);
  const protocol = settings?.protocol;
  const homeGeo = settings?.homeGeo;
  // eslint-disable-next-line react-hooks/exhaustive-deps
  const home = useMemo(() => homePoint(homeGeo), [homeGeo?.lat, homeGeo?.lon, homeGeo?.country]);
  const favoritesJson = JSON.stringify(settings?.favorites ?? []);
  // eslint-disable-next-line react-hooks/exhaustive-deps
  const favorites = useMemo(() => settings?.favorites ?? [], [favoritesJson]);
  const favoriteKeys = useMemo(() => new Set(favorites.map(targetKey)), [favorites]);

  useEffect(() => {
    if (focusSearch) {
      searchRef.current?.focus();
      searchRef.current?.select();
    }
  }, [focusSearch]);

  // The lists depend on the protocol: start over when it changes or on refresh.
  const [prevGen, setPrevGen] = useState(`${protocol}|${generation}`);
  if (prevGen !== `${protocol}|${generation}`) {
    setPrevGen(`${protocol}|${generation}`);
    setLists({});
    setChildren({});
    setIndexes({});
  }

  const loadList = useCallback((which: "traffic" | "torrent" | "streaming") => {
    setLists((l) => ({ ...l, [which]: { status: "loading" } }));
    const p: Promise<Country[] | StreamingService[]> = which === "streaming" ? api.streamingServices() : api.countries(which);
    p.then(
      (data) => setLists((l) => ({ ...l, [which]: { status: "ok", data } })),
      (e) => setLists((l) => ({ ...l, [which]: { status: "error", error: errorText(e) } })),
    );
  }, []);

  const needed: ("traffic" | "torrent" | "streaming")[] = ["traffic", "streaming"];
  if (tab === "torrent") needed.push("torrent");
  useEffect(() => {
    for (const w of needed) if (!lists[w]) loadList(w);
  });

  const childrenRef = useRef(children);
  childrenRef.current = children;
  const indexType: IndexType = tab === "torrent" ? "torrent" : "traffic";
  const requestIndex = useCallback((type: IndexType) => {
    api.cityIndex(type).then(
      (index) => setIndexes((x) => ({ ...x, [type]: index })),
      () => undefined,
    );
  }, []);
  useEffect(() => {
    if (!indexes[indexType]) requestIndex(indexType);
  }, [indexes, indexType, requestIndex]);
  useEffect(() => {
    const sub = on<CityIndex>("city-index", (index) => setIndexes((x) => ({ ...x, [index.serverType]: index })));
    return () => {
      sub.then((u) => u());
    };
  }, []);

  // Cities per country: the index, with the fresher lists of the countries opened in this view.
  const stats = useMemo(() => {
    const out: Record<IndexType, Map<string, CountryStats>> = { traffic: new Map(), torrent: new Map() };
    for (const type of ["traffic", "torrent"] as const) {
      for (const c of indexes[type]?.countries ?? []) if (c.cities.length) out[type].set(c.code, statsOf(c.cities));
    }
    for (const [k, v] of Object.entries(children)) {
      const [serverType, service, cc, city] = k.split("|");
      if (v.status !== "ok" || city || service || !cc || (serverType !== "traffic" && serverType !== "torrent")) continue;
      const cities = v.data as City[];
      if (cities.length) out[serverType].set(cc, statsOf(cities));
    }
    return out;
  }, [indexes, children]);
  const indexBuilding = !!indexes[indexType]?.building;

  const loadChildren = useCallback((t: ConnectTarget) => {
    const k = childKey(t);
    const current = childrenRef.current[k];
    if (current && current.status !== "error") return;
    childrenRef.current = { ...childrenRef.current, [k]: { status: "loading" } };
    setChildren((c) => ({ ...c, [k]: { status: "loading" } }));
    const p: Promise<City[] | Server[]> = t.city ? api.servers(t.serverType, t.countryCode!, t.city, t.service) : api.cities(t.serverType, t.countryCode!, t.service);
    p.then(
      (data) => setChildren((x) => ({ ...x, [k]: { status: "ok", data } })),
      (e) => setChildren((x) => ({ ...x, [k]: { status: "error", error: errorText(e) } })),
    );
  }, []);

  const toggle = useCallback(
    (n: Node) => {
      setExpanded((s) => {
        const next = new Set(s);
        if (next.has(n.key)) next.delete(n.key);
        else next.add(n.key);
        return next;
      });
      loadChildren(n.target);
    },
    [loadChildren],
  );

  const countryNames = useMemo(() => {
    const m = new Map<string, string>();
    const l = lists.traffic;
    if (l?.status === "ok") for (const c of l.data as Country[]) m.set(c.code, c.name);
    return m;
  }, [lists.traffic]);

  const countryMeta = useCallback(
    (cc: string, serverType: ServerType, distance: number | null) => {
      const st = serverType === "traffic" || serverType === "torrent" ? stats[serverType].get(cc) : undefined;
      const meta = [
        st ? `${st.cities.length} ${st.cities.length === 1 ? "city" : "cities"} · ${st.servers} servers` : null,
        distance != null ? formatDistance(distance) : null,
      ];
      return { meta: meta.filter(Boolean).join(" · ") || undefined, load: st?.load };
    },
    [stats],
  );

  const countryRoot = useCallback(
    (c: Country, serverType: ServerType): Node => {
      const target: ConnectTarget = { kind: "country", serverType, countryCode: c.code, countryName: c.name };
      const d = distanceTo(c.code, home);
      return { key: targetKey(target), parentKey: null, depth: 0, target, flag: c.code, title: c.name, distance: d, ...countryMeta(c.code, serverType, d) };
    },
    [home, countryMeta],
  );

  const serviceRoot = useCallback(
    (s: StreamingService): Node => {
      const countryName = countryNames.get(s.countryCode) ?? s.countryCode;
      const target: ConnectTarget = { kind: "service", serverType: "streaming", countryCode: s.countryCode, countryName, service: s.name };
      const d = distanceTo(s.countryCode, home);
      return { key: targetKey(target), parentKey: null, depth: 0, target, flag: s.countryCode, title: s.name, meta: countryName, distance: d };
    },
    [countryNames, home],
  );

  const q = query.trim().toLowerCase();
  const searching = q.length > 0;
  const rootType: ServerType = tab === "torrent" ? "torrent" : "traffic";

  // Top-level nodes (or groups of nodes while searching), plus the list state to show instead.
  const { groups, rootState } = useMemo(() => {
    const byName = (a: Node, b: Node) => a.title.localeCompare(b.title);
    const byDistance = (a: Node, b: Node) => (a.distance ?? 1e9) - (b.distance ?? 1e9) || byName(a, b);
    const byLoad = (a: Node, b: Node) => (a.load ?? 1e9) - (b.load ?? 1e9) || byName(a, b);
    const order = (list: Node[]) => [...list].sort(sort === "distance" ? byDistance : sort === "load" ? byLoad : byName);
    const countries = (type: ServerType) => {
      const l = lists[type];
      return l?.status === "ok" ? (l.data as Country[]).map((c) => countryRoot(c, type)) : [];
    };
    const services = () => {
      const l = lists.streaming;
      return l?.status === "ok" ? (l.data as StreamingService[]).map(serviceRoot) : [];
    };
    const match = (n: Node) => [n.title, n.meta ?? "", n.target.countryCode ?? "", n.target.countryName ?? ""].some((s) => s.toLowerCase().includes(q));

    if (searching) {
      const cities: Node[] = [];
      const names = lists[rootType]?.status === "ok" ? new Map((lists[rootType].data as Country[]).map((c) => [c.code, c.name])) : countryNames;
      for (const [cc, st] of stats[rootType === "torrent" ? "torrent" : "traffic"]) {
        const base: ConnectTarget = { kind: "country", serverType: rootType, countryCode: cc, countryName: names.get(cc) ?? cc };
        for (const c of st.cities) if (c.name.toLowerCase().includes(q)) cities.push(cityNode(null, base, c));
      }
      return {
        groups: [
          { label: "Countries", nodes: order(countries(rootType).filter(match)) },
          { label: "Cities", nodes: order(cities) },
          { label: "Streaming services", nodes: order(services().filter(match)) },
        ].filter((g) => g.nodes.length > 0),
        rootState: null,
      };
    }
    if (tab === "favorites") {
      const nodes = favorites.map((t): Node => {
        const d = distanceTo(t.countryCode, home);
        const country = t.kind === "country" && t.countryCode ? countryMeta(t.countryCode, t.serverType, d) : null;
        return {
          key: targetKey(t),
          parentKey: null,
          depth: 0,
          target: t,
          flag: t.countryCode ?? "",
          title: targetTitle(t),
          meta: [targetSubtitle(t) ?? (t.serverType === "torrent" ? "P2P" : null), country ? country.meta : d != null ? formatDistance(d) : null]
            .filter(Boolean)
            .join(" · "),
          distance: d,
          load: country?.load,
        };
      });
      return { groups: [{ label: "", nodes: order(nodes) }], rootState: null };
    }
    const which = tab === "streaming" ? "streaming" : rootType;
    const l = lists[which];
    const nodes = tab === "streaming" ? services() : countries(rootType);
    return { groups: [{ label: "", nodes: order(nodes) }], rootState: l?.status === "ok" ? null : l ?? { status: "loading" as const } };
  }, [searching, q, tab, lists, stats, favorites, sort, home, rootType, countryRoot, countryMeta, serviceRoot, countryNames]);

  const rows = useMemo(() => {
    const out: Row[] = [];
    const childOrder = (list: Node[]) => (sort === "load" ? [...list].sort((a, b) => (a.load ?? 0) - (b.load ?? 0)) : list);
    const walk = (n: Node) => {
      const canExpand = expandable(n.target);
      const isOpen = canExpand && expanded.has(n.key);
      out.push({ type: "node", node: n, expandable: canExpand, expanded: isOpen });
      if (!isOpen) return;
      const c = children[childKey(n.target)];
      if (!c || c.status === "loading") out.push({ type: "state", key: `${n.key}#state`, depth: n.depth + 1, state: "loading" });
      else if (c.status === "error") out.push({ type: "state", key: `${n.key}#state`, depth: n.depth + 1, state: "error", error: c.error, retry: () => loadChildren(n.target) });
      else {
        const kids = n.target.city ? (c.data as Server[]).map((s) => serverNode(n, s)) : (c.data as City[]).map((x) => cityNode(n, n.target, x));
        childOrder(kids).forEach(walk);
      }
    };
    for (const g of groups) {
      if (g.label) out.push({ type: "group", key: `group-${g.label}`, label: `${g.label} (${g.nodes.length})` });
      g.nodes.forEach(walk);
    }
    return out;
  }, [groups, expanded, children, sort, loadChildren]);

  const nodes = rows.filter((r): r is Extract<Row, { type: "node" }> => r.type === "node");
  const tabbableKey = nodes.some((r) => r.node.key === activeKey) ? activeKey : nodes[0]?.node.key;

  const connectedTarget = useMemo(
    () => (status?.phase === "connected" && status.target ? { ...status.target, server: status.target.server ?? status.server } : null),
    [status?.phase, status?.target, status?.server],
  );

  const onConnect = useCallback((n: Node) => void selectAndConnect(n.target), [selectAndConnect]);
  const onFavorite = useCallback((n: Node) => void toggleFavorite(n.target), [toggleFavorite]);
  const onFocusRow = useCallback((key: string) => setActiveKey(key), []);

  const focusKey = (key: string | null | undefined) => {
    if (!key) return;
    setActiveKey(key);
    treeRef.current?.querySelector<HTMLElement>(`[data-key="${CSS.escape(key)}"]`)?.focus();
  };

  const onTreeKey = (e: KeyboardEvent<HTMLDivElement>) => {
    const i = nodes.findIndex((r) => r.node.key === activeKey);
    const r = nodes[i];
    if (!r || (fromButton(e) && (e.key === "Enter" || e.key === " ")) || e.ctrlKey || e.metaKey || e.altKey) return;
    const page = Math.max(1, Math.floor((treeRef.current?.clientHeight ?? 500) / 52) - 1);
    switch (e.key) {
      case "ArrowDown":
        focusKey(nodes[Math.min(i + 1, nodes.length - 1)]?.node.key);
        break;
      case "ArrowUp":
        focusKey(nodes[Math.max(i - 1, 0)]?.node.key);
        break;
      case "PageDown":
        focusKey(nodes[Math.min(i + page, nodes.length - 1)]?.node.key);
        break;
      case "PageUp":
        focusKey(nodes[Math.max(i - page, 0)]?.node.key);
        break;
      case "Home":
        focusKey(nodes[0]?.node.key);
        break;
      case "End":
        focusKey(nodes[nodes.length - 1]?.node.key);
        break;
      case "ArrowRight":
        if (!r.expandable) return;
        if (!r.expanded) toggle(r.node);
        else focusKey(nodes[i + 1]?.node.parentKey === r.node.key ? nodes[i + 1]?.node.key : null);
        break;
      case "ArrowLeft":
        if (r.expanded) toggle(r.node);
        else focusKey(r.node.parentKey);
        break;
      case "Enter":
        onConnect(r.node);
        break;
      case " ":
        if (r.expandable) toggle(r.node);
        break;
      case "f":
      case "F":
        onFavorite(r.node);
        break;
      case "Escape":
        if (!query) return;
        setQuery("");
        searchRef.current?.focus();
        break;
      default:
        return;
    }
    e.preventDefault();
  };

  const refresh = async () => {
    try {
      await api.refreshLists();
    } catch (e) {
      setToast(errorText(e));
    }
    setExpanded(new Set());
    setGeneration((g) => g + 1);
  };
  const onSearchFocus = () => requestIndex(indexType);

  const info = TABS.find((t) => t.id === tab)!;
  const nothing = !rootState && nodes.length === 0;

  return (
    <section className="locations" aria-label="Locations">
      <div className="loc-head">
        <div className="loc-title-row">
          {onBack && (
            <button className="icon-btn" onClick={onBack} aria-label="Back" title="Back (Esc)">
              <Icon.Back size={18} />
            </button>
          )}
          <h2>Locations</h2>
          <button className="icon-btn" title="Refresh the lists" aria-label="Refresh the server lists" onClick={refresh}>
            <Icon.Refresh size={16} />
          </button>
        </div>
        <label className="search">
          <Icon.Search size={16} />
          <input
            ref={searchRef}
            placeholder="Search countries, cities, services…"
            value={query}
            onChange={(e) => setQuery(e.target.value)}
            onKeyDown={(e) => {
              if (e.key === "ArrowDown") {
                e.preventDefault();
                focusKey(tabbableKey);
              } else if (e.key === "Escape" && query) {
                e.stopPropagation();
                setQuery("");
              }
            }}
            onFocus={onSearchFocus}
            spellCheck={false}
            aria-label="Search locations"
            aria-keyshortcuts="Control+F"
          />
          {query ? (
            <button className="icon-btn tiny" onClick={() => setQuery("")} aria-label="Clear the search">
              <Icon.Close size={13} />
            </button>
          ) : (
            <kbd>Ctrl F</kbd>
          )}
        </label>
        <div className={`tabs ${searching ? "dimmed" : ""}`} role="tablist" aria-label="Server categories">
          {TABS.map((t) => (
            <button key={t.id} role="tab" aria-selected={tab === t.id} className={tab === t.id ? "active" : ""} onClick={() => onTab(t.id)}>
              {t.label}
              {t.id === "favorites" && favorites.length > 0 && <span className="count">{favorites.length}</span>}
            </button>
          ))}
        </div>
        <div className="loc-tools">
          <span className="loc-hint">
            {searching ? (indexBuilding ? "Searching all locations · loading cities…" : "Searching all locations") : info.hint}
          </span>
          <div className="mini-seg" role="radiogroup" aria-label="Sort">
            {(
              [
                ["name", "A–Z", "Sort by name"],
                ["distance", "Nearest", "Sort countries by distance"],
                ["load", "Least busy", "Sort by load"],
              ] as const
            ).map(([id, label, title]) => (
              <button key={id} role="radio" aria-checked={sort === id} className={sort === id ? "active" : ""} onClick={() => setSort(id)} title={title}>
                {label}
              </button>
            ))}
          </div>
        </div>
      </div>

      <div className="loc-body">
        {rootState?.status === "loading" && (
          <div className="list-state" role="status">
            <Spinner /> Loading locations…
          </div>
        )}
        {rootState?.status === "error" && (
          <div className="list-state error" role="alert">
            <Icon.Alert size={18} />
            <span>{rootState.error}</span>
            <button className="btn small outline" onClick={() => setGeneration((g) => g + 1)}>
              Retry
            </button>
          </div>
        )}
        {nothing && (
          <div className="empty-state">
            <Ghost size={56} tone="muted" />
            {searching ? (
              <>
                <strong>No match for “{query.trim()}”</strong>
                {indexBuilding && <span>The list of cities is still loading. Try again in a moment.</span>}
              </>
            ) : tab === "favorites" ? (
              <>
                <strong>No favorites yet</strong>
                <span>Use the star next to any location, or press F on a selected row.</span>
              </>
            ) : (
              <strong>Nothing to show here</strong>
            )}
          </div>
        )}
        {nodes.length > 0 && (
          <div role="tree" aria-label={searching ? "Search results" : `${info.label} locations`} ref={treeRef} onKeyDown={onTreeKey} className="tree">
            {rows.map((r) =>
              r.type === "group" ? (
                <div key={r.key} className="tree-group" role="presentation">
                  {r.label}
                </div>
              ) : r.type === "state" ? (
                <div key={r.key} className={`tree-state ${r.state}`} style={{ ["--depth" as string]: r.depth }} role="presentation">
                  {r.state === "loading" ? (
                    <>
                      <Spinner size={14} /> Loading…
                    </>
                  ) : (
                    <>
                      <Icon.Alert size={14} /> {r.error}
                      <button className="link" onClick={r.retry}>
                        Retry
                      </button>
                    </>
                  )}
                </div>
              ) : (
                <TreeRow
                  key={r.node.key}
                  node={r.node}
                  canExpand={r.expandable}
                  expanded={r.expanded}
                  connected={isConnected(r.node.target, connectedTarget)}
                  fav={favoriteKeys.has(targetKey(r.node.target))}
                  tabbable={r.node.key === tabbableKey}
                  onToggle={toggle}
                  onConnect={onConnect}
                  onFavorite={onFavorite}
                  onFocusRow={onFocusRow}
                />
              ),
            )}
          </div>
        )}
      </div>
      <div className="loc-foot" aria-hidden="true">
        <span>
          <kbd>↑</kbd>
          <kbd>↓</kbd> move
        </span>
        <span>
          <kbd>→</kbd> open
        </span>
        <span>
          <kbd>Enter</kbd> connect
        </span>
        <span>
          <kbd>F</kbd> favorite
        </span>
      </div>
    </section>
  );
}
