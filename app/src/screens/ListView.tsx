import { useEffect, useMemo, useRef, useState } from "react";
import { defaultRangeExtractor, useVirtualizer } from "@tanstack/react-virtual";
import { api } from "../lib/api";
import type { Game, NowPlaying, Via } from "../lib/types";
import { defaultWay, folderGone, FOLDER_GONE_HINT } from "../lib/ways";
import { STATUSES, STORE_LABEL } from "../lib/types";
import { formatBytes, formatGameLastPlayed, formatGamePlaytime, formatPlaytime } from "../lib/format";
import { Art } from "../components/Art";
import { isMenuKey } from "../components/CoverGrid";
import { GameMenu, type PanelAction } from "../components/GameMenu";
import { Icon } from "../components/Icon";
import { PauseButton } from "../components/Timing";
import { liveSecs, sittingSecs, useNowSecs } from "../lib/clock";
import { HiddenBar } from "../components/HiddenBar";
import { savedInfo, useGameInfo, useSavedInfo } from "../lib/gameInfo";
import { NO_NARROW, sortGames, type InfoOf } from "../lib/arrange";
import { setPrefs, usePrefs } from "../lib/prefs";
import { ArrangeMenu } from "../components/ArrangeMenu";
import { StoreIcon } from "../components/StoreIcon";
import { ArtworkPicker } from "../components/ArtworkPicker";
import { StoreMatch } from "../components/StoreMatch";
import { WaysToPlay } from "../components/WaysToPlay";
import { SmartEditor } from "../components/SmartEditor";
import { PlayHistory } from "../components/PlayHistory";

type Group = { id: string; title: string; games: Game[] };
/** The list is virtualized as one run of group headings and game rows. */
type Item = { kind: "group"; group: Group; open: boolean } | { kind: "row"; game: Game };
const ROW_H = 38;
const GROUP_H = 31;

/**
 * The library as a list of titles beside a full detail page for the selected
 * game: quicker to scan a big library by name than a wall of covers.
 */
export function ListView({
  hiddenView,
  onLeaveHidden,
  revealId,
  version,
  focused,
  playing,
  onFocusGame,
  onPrimary,
  onToggleHidden,
  onToggleFavorite,
}: {
  hiddenView: boolean;
  /** Leaves the hidden view. */
  onLeaveHidden?: () => void;
  /** A game to scroll to once the list loads (opened from Stats). */
  revealId?: number | null;
  version: number;
  focused: Game | null;
  playing: NowPlaying[];
  onFocusGame: (g: Game | null) => void;
  onPrimary: (g: Game, via?: Via) => void;
  onToggleHidden: (g: Game) => void;
  onToggleFavorite: (g: Game) => void;
}) {
  const [games, setGames] = useState<Game[] | null>(null);
  const [loadError, setLoadError] = useState<string | null>(null);
  const [search, setSearch] = useState("");
  const [installedOnly, setInstalledOnly] = useState(false);
  const sort = usePrefs().librarySort;
  const [arrangeAt, setArrangeAt] = useState<DOMRect | null>(null);
  const infoTick = useSavedInfo();
  const [closed, setClosed] = useState<Set<string>>(new Set());
  const [menu, setMenu] = useState<{ game: Game; x: number; y: number; anchor?: DOMRect; play?: boolean } | null>(null);
  const [panel, setPanel] = useState<PanelAction | null>(null);
  const [nonce, setNonce] = useState(0);
  const playRef = useRef<HTMLButtonElement>(null);

  useEffect(() => {
    let live = true;
    api
      .listGames({ install: installedOnly ? "installed" : "all", stores: [], search: search || null, hidden_only: hiddenView })
      .then((g) => {
        if (!live) return;
        setGames(g);
        setLoadError(null);
      })
      .catch((e) => live && setLoadError(String(e)));
    return () => {
      live = false;
    };
  }, [search, installedOnly, hiddenView, version]);

  const groups = useMemo<Group[]>(() => {
    const info: InfoOf = (id) => {
      const i = savedInfo(id);
      return i && { details: i.details, bytes: i.install?.bytes ?? null };
    };
    const list = sortGames(games ?? [], sort, info);
    if (hiddenView) return [{ id: "hidden", title: "Hidden games", games: list }];
    return [
      { id: "installed", title: "Installed", games: list.filter((g) => g.installed) },
      { id: "offline", title: "Drive not connected", games: list.filter((g) => !g.installed && g.offline_drive) },
      { id: "rest", title: "Not installed", games: list.filter((g) => !g.installed && !g.offline_drive) },
    ].filter((g) => g.games.length > 0);
  }, [games, hiddenView, sort, infoTick]);

  // Keep a game selected: the fresh copy of the current one, else the first.
  useEffect(() => {
    if (!games) return;
    const fresh = focused && games.find((g) => g.id === focused.id);
    if (fresh) {
      if (fresh !== focused) onFocusGame(fresh);
      return;
    }
    if (games.length === 0 && search && focused) return;
    onFocusGame(games.find((g) => g.installed) ?? games[0] ?? null);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [games]);

  const openMenu = (g: Game, x: number, y: number, anchor?: DOMRect, play?: boolean) => {
    onFocusGame(g);
    setMenu({ game: g, x, y, anchor, play });
  };
  const toggleGroup = (id: string) =>
    setClosed((cur) => {
      const next = new Set(cur);
      if (next.has(id)) next.delete(id);
      else next.add(id);
      return next;
    });
  const backToRow = () => focused && document.querySelector<HTMLElement>(`.lv-row[data-game="${focused.id}"]`)?.focus();

  // Only the rows on screen exist, so 2,000+ games load, search and move at
  // once. The selected row is always kept, even scrolled away, so focus and
  // "back to the list" still find it.
  const scrollRef = useRef<HTMLDivElement>(null);
  const items = useMemo<Item[]>(
    () =>
      groups.flatMap((group) => {
        const open = !closed.has(group.id);
        return [{ kind: "group", group, open } as Item, ...(open ? group.games.map((game) => ({ kind: "row", game }) as Item) : [])];
      }),
    [groups, closed],
  );
  const selectedAt = useMemo(
    () => (focused ? items.findIndex((it) => it.kind === "row" && it.game.id === focused.id) : -1),
    [items, focused],
  );
  const v = useVirtualizer({
    count: items.length,
    getScrollElement: () => scrollRef.current,
    estimateSize: (i) => (items[i].kind === "group" ? GROUP_H : ROW_H),
    getItemKey: (i) => {
      const it = items[i];
      return it.kind === "group" ? `group-${it.group.id}` : it.game.id;
    },
    overscan: 12,
    rangeExtractor: (range) => {
      const shown = defaultRangeExtractor(range);
      return selectedAt < 0 || shown.includes(selectedAt) ? shown : [...shown, selectedAt].sort((a, b) => a - b);
    },
  });
  // A game opened from Stats may be far down the list: bring it to the
  // middle once, when it first shows.
  const revealed = useRef(false);
  useEffect(() => {
    if (revealed.current || !revealId || selectedAt < 0 || focused?.id !== revealId) return;
    revealed.current = true;
    v.scrollToIndex(selectedAt, { align: "center" });
  }, [revealId, selectedAt, focused, v]);

  const count = games?.length ?? 0;

  return (
    <div className={`listview${hiddenView ? " hidden-view" : ""}`}>
      {menu && (
        <GameMenu
          game={menu.game}
          x={menu.x}
          y={menu.y}
          anchor={menu.anchor}
          start={menu.play ? "play" : "main"}
          onClose={() => {
            if (menu.anchor) document.querySelector<HTMLElement>(menu.play ? ".lv-ways" : ".lv-more")?.focus();
            else document.querySelector<HTMLElement>(`.lv-row[data-game="${menu.game.id}"]`)?.focus();
            setMenu(null);
          }}
          onPrimary={onPrimary}
          onToggleFavorite={onToggleFavorite}
          onToggleHidden={onToggleHidden}
          onPanel={setPanel}
        />
      )}
      {panel === "artwork" && focused && (
        <ArtworkPicker game={focused} onClose={() => setPanel(null)} onDone={() => setNonce((n) => n + 1)} />
      )}
      {panel === "ways" && focused && <WaysToPlay game={focused} onClose={() => setPanel(null)} />}
      {panel === "smart" && focused && <SmartEditor game={focused} onClose={() => setPanel(null)} />}
      {panel === "history" && focused && <PlayHistory game={focused} onClose={() => setPanel(null)} />}
      {panel === "match" && focused && (
        <StoreMatch game={focused} onClose={() => setPanel(null)} onDone={() => (setPanel(null), setNonce((n) => n + 1))} />
      )}

      <aside className="lv-side glass" aria-label="Games">
        {hiddenView && onLeaveHidden && <HiddenBar count={games?.length ?? null} onBack={onLeaveHidden} />}
        <div className="lv-tools">
          <label className={`search ${search ? "has-value" : ""}`} title="Search">
            <Icon name="search" size={16} />
            <input
              data-nav
              placeholder={hiddenView ? "Search hidden" : `Search ${count} games`}
              value={search}
              onChange={(e) => setSearch(e.target.value)}
              onKeyDown={(e) => e.key === "Escape" && setSearch("")}
              aria-label="Search games"
            />
          </label>
          <div className="seg" role="group" aria-label="Install state">
            <button data-nav aria-pressed={!installedOnly} onClick={() => setInstalledOnly(false)}>
              All
            </button>
            <button data-nav aria-pressed={installedOnly} onClick={() => setInstalledOnly(true)}>
              Installed
            </button>
          </div>
          <button
            className="icon-btn small"
            data-nav
            title="Sort"
            aria-label="Sort"
            aria-haspopup="menu"
            aria-expanded={arrangeAt !== null}
            onMouseDown={(e) => arrangeAt && e.stopPropagation()}
            onClick={(e) => {
              const at = e.currentTarget.getBoundingClientRect();
              setArrangeAt((cur) => (cur ? null : at));
            }}
          >
            <Icon name="sliders" size={15} />
          </button>
          {arrangeAt && (
            <ArrangeMenu
              anchor={arrangeAt}
              sort={sort}
              narrow={NO_NARROW}
              genres={[]}
              hiddenCount={0}
              onSort={(s) => setPrefs({ librarySort: s })}
              onNarrow={() => {}}
              onClose={() => setArrangeAt(null)}
            />
          )}
        </div>
        <div className="lv-scroll" ref={scrollRef}>
          {loadError && (
            <p className="lv-note" role="alert">
              Couldn't load your library. {loadError}
            </p>
          )}
          {games && games.length === 0 && (
            <p className="lv-note">
              {search ? "No games match." : hiddenView ? "Nothing hidden. Games you hide land here." : "Your library is empty. Connect a store in Settings."}
            </p>
          )}
          <div className="lv-items" style={{ height: v.getTotalSize() }}>
            {v.getVirtualItems().map((vi) => {
              const it = items[vi.index];
              const place = { transform: `translateY(${vi.start}px)` };
              if (it.kind === "group") {
                const grp = it.group;
                return (
                  <button
                    key={vi.key}
                    ref={v.measureElement}
                    data-index={vi.index}
                    style={place}
                    className="lv-group"
                    data-nav
                    aria-expanded={it.open}
                    onClick={() => toggleGroup(grp.id)}
                  >
                    <Icon name="chevronRight" size={14} />
                    {grp.title}
                    <small>{grp.games.length}</small>
                  </button>
                );
              }
              const g = it.game;
              const isPlaying = playing.some((p) => p.game_id === g.id && !p.closed_at);
              return (
                <button
                  key={vi.key}
                  ref={v.measureElement}
                  data-index={vi.index}
                  style={place}
                  className={`lv-row${g.installed ? "" : " dim"}`}
                  data-nav
                  data-game={g.id}
                  aria-current={focused?.id === g.id ? "true" : undefined}
                  onFocus={() => onFocusGame(g)}
                  onClick={() => onFocusGame(g)}
                  onDoubleClick={() => onPrimary(g)}
                  onKeyDown={(e) => {
                    if (e.key === "Enter") {
                      e.preventDefault();
                      onFocusGame(g);
                      playRef.current?.focus();
                    } else if (isMenuKey(e)) {
                      e.preventDefault();
                      const r = e.currentTarget.getBoundingClientRect();
                      openMenu(g, r.left + 40, r.bottom);
                    }
                  }}
                  onContextMenu={(e) => {
                    e.preventDefault();
                    openMenu(g, e.clientX, e.clientY);
                  }}
                >
                  <span className="lv-thumb">
                    <Art src={g.cover ?? g.hero} title="" />
                  </span>
                  <span className="lv-name">{g.title}</span>
                  {isPlaying ? (
                    <span className="lv-live" title="Playing now" />
                  ) : g.hidden ? (
                    <Icon name="hidden" size={13} className="lv-hidden" />
                  ) : (
                    g.favorite && <Icon name="star" size={13} className="lv-fav" />
                  )}
                </button>
              );
            })}
          </div>
        </div>
      </aside>

      {focused ? (
        <Detail
          game={focused}
          plain={hiddenView}
          nonce={nonce}
          playRef={playRef}
          session={playing.find((p) => p.game_id === focused.id) ?? null}
          onPrimary={onPrimary}
          onToggleHidden={onToggleHidden}
          onToggleFavorite={onToggleFavorite}
          onMore={(r) => openMenu(focused, 0, 0, r)}
          onWays={(r) => openMenu(focused, 0, 0, r, true)}
          onHistory={() => setPanel("history")}
          onBack={backToRow}
        />
      ) : (
        <div className="lv-detail" />
      )}
    </div>
  );
}

function Detail({
  game,
  nonce,
  plain,
  playRef,
  session,
  onPrimary,
  onToggleHidden,
  onToggleFavorite,
  onMore,
  onWays,
  onHistory,
  onBack,
}: {
  onWays: (anchor: DOMRect) => void;
  onHistory: () => void;
  game: Game;
  nonce: number;
  /** No wide art: the hidden view. */
  plain: boolean;
  playRef: React.RefObject<HTMLButtonElement | null>;
  session: NowPlaying | null;
  onPrimary: (g: Game, via?: Via) => void;
  onToggleHidden: (g: Game) => void;
  onToggleFavorite: (g: Game) => void;
  onMore: (anchor: DOMRect) => void;
  onBack: () => void;
}) {
  const { details, install } = useGameInfo(game, nonce);
  const now = useNowSecs(session !== null);
  const [logoFailed, setLogoFailed] = useState(false);
  useEffect(() => setLogoFailed(false), [game.id]);
  const stores = [...new Set(game.entries.map((e) => e.store))];
  const status = STATUSES.find((s) => s.id === game.status)?.label;
  const studio = details?.developers[0];
  const publisher = details?.publishers.find((p) => p !== studio);

  return (
    <section
      className="lv-detail"
      aria-label={`${game.title} details`}
      onKeyDown={(e) => {
        if (e.key === "Escape" && !e.defaultPrevented) {
          e.preventDefault();
          onBack();
        }
      }}
    >
      {/* Keyed, so the art fades in for each game; the rest stays put and keeps focus. */}
      <div className={`lv-hero${game.hero && !plain ? "" : " no-art"}`} key={game.id}>
        {game.hero && !plain ? <Art src={game.hero} title="" /> : <div className="lv-hero-blank" />}
        <div className="lv-hero-title">
          {game.logo && !logoFailed ? (
            <img src={game.logo} alt={game.title} draggable={false} onError={() => setLogoFailed(true)} />
          ) : (
            <h1>{game.title}</h1>
          )}
        </div>
      </div>

      <div className="lv-bar glass">
        {game.offline_drive ? (
          <button ref={playRef} className="lv-play" data-nav disabled title={`Connect drive ${game.offline_drive} to play.`}>
            <Icon name="folder" size={18} />
            Drive not connected
          </button>
        ) : folderGone(game) ? (
          <button ref={playRef} className="lv-play" data-nav disabled title={FOLDER_GONE_HINT}>
            <Icon name="folder" size={18} />
            Not installed
          </button>
        ) : (
          <button ref={playRef} className={`lv-play${game.installed ? "" : " install"}`} data-nav onClick={() => onPrimary(game)}>
            <Icon name={game.installed || defaultWay(game) ? "play" : "download"} size={18} />
            {defaultWay(game) ? (
              <>
                Play <small className="via">{defaultWay(game)!.name}</small>
              </>
            ) : game.installed ? (
              "Play"
            ) : (
              "Install"
            )}
          </button>
        )}
        {game.launch_options.length > 0 && (
          <button
            className="icon-btn lv-ways"
            data-nav
            aria-label="Other ways to play"
            title="Other ways to play"
            aria-haspopup="menu"
            onClick={(e) => onWays(e.currentTarget.getBoundingClientRect())}
          >
            <Icon name="chevronDown" />
          </button>
        )}
        {session && !session.closed_at ? (
          <div className="lv-stat lv-sitting">
            <span>{session.paused ? (session.paused === "away" ? "Idle" : "Paused") : "Playing now"}</span>
            <b>
              <Icon name={session.paused ? "pause" : "stopwatch"} size={session.paused ? 11 : 14} />
              {session.paused && sittingSecs(session, now) < 60 ? "Under a minute" : formatPlaytime(Math.max(60, sittingSecs(session, now)))}
            </b>
          </div>
        ) : (
          <div className="lv-stat">
            <span>Last played</span>
            <b>{formatGameLastPlayed(session?.closed_at ?? game.last_played, game.playtime_secs + liveSecs(session, now))}</b>
          </div>
        )}
        {session && !session.closed_at && <PauseButton session={session} />}
        <div className="lv-stat">
          <span>Play time</span>
          <b>
            <button className="link" data-nav title="Every session, by month" onClick={onHistory}>
              {formatGamePlaytime(game.playtime_secs + liveSecs(session, now), session?.started_at ?? game.last_played)}
            </button>
          </b>
        </div>
        <span className="spacer" />
        <span className="lv-stores">
          {stores.map((s) => (
            <span key={s} title={STORE_LABEL[s]}>
              <StoreIcon store={s} size={16} />
            </span>
          ))}
        </span>
        <button
          className="icon-btn"
          data-nav
          aria-label={game.favorite ? "Remove from favourites" : "Add to favourites"}
          aria-pressed={game.favorite}
          onClick={() => onToggleFavorite(game)}
        >
          <Icon name="star" />
        </button>
        <button
          className="icon-btn lv-more"
          data-nav
          aria-label="More options"
          aria-haspopup="menu"
          onClick={(e) => onMore(e.currentTarget.getBoundingClientRect())}
        >
          <Icon name="more" />
        </button>
      </div>

      <div className="lv-body">
        {game.hidden && (
          <button className="btn" data-nav onClick={() => onToggleHidden(game)}>
            <Icon name="eye" size={16} />
            Show in library
          </button>
        )}
        <dl className="lv-facts">
          {status && (
            <div>
              <dt>Status</dt>
              <dd>
                <span className={`status-dot ${game.status}`} /> {status}
              </dd>
            </div>
          )}
          {details && details.genres.length > 0 && (
            <div>
              <dt>Genre</dt>
              <dd>{details.genres.slice(0, 3).join(", ")}</dd>
            </div>
          )}
          {details?.release_date && (
            <div>
              <dt>Released</dt>
              <dd>{details.release_date}</dd>
            </div>
          )}
          {studio && (
            <div>
              <dt>Developer</dt>
              <dd>{studio}</dd>
            </div>
          )}
          {publisher && (
            <div>
              <dt>Publisher</dt>
              <dd>{publisher}</dd>
            </div>
          )}
          <div>
            <dt>Store</dt>
            <dd>{stores.map((s) => STORE_LABEL[s]).join(", ")}</dd>
          </div>
        </dl>
        {details && details.features.length > 0 && (
          <ul className="features" aria-label="Features">
            {details.features.slice(0, 8).map((f) => (
              <li key={f}>{f}</li>
            ))}
          </ul>
        )}
        {install && (
          <button className="install-row" data-nav title={`Open ${install.path}`} onClick={() => api.openInstallFolder(game.id)}>
            <Icon name="folder" size={15} />
            <span className="path">{install.path}</span>
            {install.bytes != null && <span className="size">{formatBytes(install.bytes)}</span>}
          </button>
        )}
      </div>
    </section>
  );
}
