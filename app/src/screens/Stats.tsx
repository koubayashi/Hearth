import { useEffect, useMemo, useState } from "react";
import { api } from "../lib/api";
import { computeStats, hours, type Stats as StatsData, type Week } from "../lib/stats";
import { formatBytes, formatPlaytime } from "../lib/format";
import { Icon } from "../components/Icon";
import { Art } from "../components/Art";
import { useDriveUse } from "./Storage";
import { STATUSES, STORE_LABEL, type Game, type GameStatus, type PlaySession } from "../lib/types";
import { StoreIcon } from "../components/StoreIcon";
import { possessive, useGamerTag } from "../lib/gamertag";
import { RECENT_WINDOWS, recentByGame } from "../lib/history";

/** Playtime and library numbers: store totals for all-time, Hearth's own sessions for anything dated. */
export function Stats({
  version,
  onOpenGame,
  onOpenStatus,
  onOpenStorage,
}: {
  version: number;
  /** Open the Storage page. */
  onOpenStorage: () => void;
  /** Show this game in the library. */
  onOpenGame: (g: Game) => void;
  /** Show this status's shelf in Collections. */
  onOpenStatus: (status: GameStatus) => void;
}) {
  const [data, setData] = useState<{ games: Game[]; sessions: PlaySession[] } | null>(null);
  const [loadError, setLoadError] = useState<string | null>(null);
  const name = useGamerTag();

  useEffect(() => {
    let live = true;
    Promise.all([
      api.listGames({ install: "all", stores: [], search: null, hidden_only: false }),
      api.playSessions(),
    ])
      .then(([games, sessions]) => {
        if (!live) return;
        setData({ games, sessions });
        setLoadError(null);
      })
      .catch((e) => live && setLoadError(String(e)));
    return () => {
      live = false;
    };
  }, [version]);

  const s = useMemo(() => (data ? computeStats(data.games, data.sessions) : null), [data]);
  if (!s) {
    return (
      <div className="scroll">
        {loadError && (
          <div className="empty" role="alert">
            <h3>Couldn't load your stats</h3>
            {loadError}
          </div>
        )}
      </div>
    );
  }

  const podium = s.top.slice(0, 3);
  const rest = s.top.slice(3);
  const stores = s.stores.filter((st) => st.secs > 0);

  return (
    <div className="scroll stats-scroll">
      <div className="stats">
        <h1>{name ? `${possessive(name)} stats` : "Stats"}</h1>

        <Headline s={s} onOpenGame={onOpenGame} />

        <section>
          <h2>
            Activity <small>last {s.weeks.length} weeks</small>
          </h2>
          <Activity s={s} />
        </section>

        <Recent games={data!.games} sessions={data!.sessions} onOpenGame={onOpenGame} />

        {podium.length > 0 && (
          <section>
            <h2>Most played</h2>
            <ol className="podium">
              {podium.map(({ game, secs }, i) => (
                <li key={game.id}>
                  <button className="podium-item" data-nav onClick={() => onOpenGame(game)} title={`Show ${game.title} in the library`}>
                    {game.cover ? <Art src={game.cover} title="" /> : <span className="podium-art" />}
                    <span className="podium-text">
                      <span className="rank">{i + 1}</span>
                      <b>{game.title}</b>
                      <span>{formatPlaytime(secs)}</span>
                    </span>
                  </button>
                </li>
              ))}
            </ol>
            {rest.length > 0 && (
              <ol className="ranked" start={4} style={{ ["--rows" as string]: Math.ceil(rest.length / 2) }}>
                {rest.map(({ game, secs }, i) => (
                  <li key={game.id}>
                    <button data-nav onClick={() => onOpenGame(game)} title={`Show ${game.title} in the library`}>
                      <span className="rank">{i + 4}</span>
                      <span className="name">{game.title}</span>
                      <span className="value">{hours(secs)}</span>
                    </button>
                  </li>
                ))}
              </ol>
            )}
          </section>
        )}

        <div className="stats-pair">
          {stores.length > 0 && (
            <section>
              <h2>By store</h2>
              <ul className="figures">
                {stores.map((st) => (
                  <li key={st.store}>
                    <span className="figure-label">
                      <StoreIcon store={st.store} size={15} />
                      {STORE_LABEL[st.store]}
                    </span>
                    <b>{hours(st.secs)}</b>
                    <small>
                      {st.games} {st.games === 1 ? "game" : "games"}
                    </small>
                  </li>
                ))}
              </ul>
            </section>
          )}

          <section>
            <h2>Library</h2>
            <p className="library-line">
              <b>{s.played}</b> of {s.games} games played
            </p>
            <ul className="figures statuses">
              {STATUSES.map((st) => (
                <li key={st.id}>
                  <button data-nav onClick={() => onOpenStatus(st.id)} title={`Show ${st.label} in Collections`}>
                    <span className="figure-label">
                      <span className={`status-dot ${st.id}`} />
                      {st.label}
                    </span>
                    <b>{s.statuses[st.id]}</b>
                  </button>
                </li>
              ))}
            </ul>
          </section>
        </div>

        <StorageSummary version={version} onOpen={onOpenStorage} />
      </div>
    </div>
  );
}

/** How full each drive is, and the way into Storage to clear space. */
function StorageSummary({ version, onOpen }: { version: number; onOpen: () => void }) {
  const { use } = useDriveUse(version);
  if (!use) return null;
  const total = use.reduce((n, d) => n + d.gameBytes, 0);
  const shown = use.filter((d) => d.space);
  if (shown.length === 0) return null;
  return (
    <section>
      <div className="storage-head">
        <h2>
          Storage {total > 0 && <small>{formatBytes(total)} of games</small>}
        </h2>
        <button className="btn" data-nav onClick={onOpen}>
          <Icon name="drive" size={15} />
          Manage storage
        </button>
      </div>
      <ul className="drive-lines">
        {shown.map((d) => {
          const s = d.space!;
          const other = Math.max(0, s.total - s.free - d.gameBytes);
          const pct = (n: number) => `${Math.min(100, (n / s.total) * 100)}%`;
          return (
            <li key={d.root} className="drive-line">
              <b>
                {d.root} {d.label && <span>{d.label}</span>}
              </b>
              <div className="drive-bar" role="img" aria-label={`${d.root}: games ${formatBytes(d.gameBytes)}, ${formatBytes(s.free)} free of ${formatBytes(s.total)}`}>
                <span className="seg-games" style={{ width: pct(d.gameBytes) }} />
                <span className="seg-other" style={{ width: pct(other) }} />
              </div>
              <small>{formatBytes(s.free)} free</small>
            </li>
          );
        })}
      </ul>
    </section>
  );
}

/**
 * The headline: the totals in one sentence, over the art of the game you
 * have played most, which is also a way into it.
 */
function Headline({ s, onOpenGame }: { s: StatsData; onOpenGame: (g: Game) => void }) {
  const top = s.top[0];
  const art = top?.game.hero ?? top?.game.cover ?? null;
  const h = Math.round(s.totalSecs / 3600);
  const total = s.totalSecs === 0 ? "No playtime yet" : h === 0 ? "Under an hour" : `${h.toLocaleString()} ${h === 1 ? "hour" : "hours"}`;
  return (
    <header className={`stats-hero${art ? " has-art" : ""}`}>
      {art && <Art className="stats-hero-art" src={art} title="" />}
      <div className="stats-hero-text">
        <p className="stats-hero-total">
          {total}
          <span> across {s.played} {s.played === 1 ? "game" : "games"}</span>
        </p>
        <p className="stats-hero-sub">
          {s.installed} installed
          {s.sessions > 0 && `, ${hours(s.thisWeekSecs)} played this week`}
        </p>
      </div>
      {top && (
        <button className="stats-hero-game" data-nav onClick={() => onOpenGame(top.game)}>
          Most played <b>{top.game.title}</b>
          <span>{formatPlaytime(top.secs)}</span>
        </button>
      )}
    </header>
  );
}

/** What each game added up to lately: the last week, two weeks or month. */
function Recent({ games, sessions, onOpenGame }: { games: Game[]; sessions: PlaySession[]; onOpenGame: (g: Game) => void }) {
  const [days, setDays] = useState<number>(7);
  const byId = useMemo(() => new Map(games.map((g) => [g.id, g])), [games]);
  const rows = useMemo(
    () =>
      recentByGame(sessions, days)
        .flatMap(({ gameId, secs }) => (byId.has(gameId) ? [{ game: byId.get(gameId)!, secs }] : []))
        .slice(0, 10),
    [sessions, days, byId],
  );
  // Nothing timed in the last month: the section would only say so.
  if (recentByGame(sessions, 30).length === 0) return null;
  return (
    <section>
      <div className="storage-head">
        <h2>Recent playtime</h2>
        <div className="seg seg-boxed" role="group" aria-label="Period">
          {RECENT_WINDOWS.map((n) => (
            <button key={n} data-nav aria-pressed={days === n} onClick={() => setDays(n)}>
              Last {n} days
            </button>
          ))}
        </div>
      </div>
      {rows.length === 0 ? (
        <p className="recent-none">Nothing played in the last {days} days.</p>
      ) : (
        <ol className="ranked" style={{ ["--rows" as string]: Math.ceil(rows.length / 2) }}>
          {rows.map(({ game, secs }, i) => (
            <li key={game.id}>
              <button data-nav onClick={() => onOpenGame(game)} title={`Show ${game.title} in the library`}>
                <span className="rank">{i + 1}</span>
                <span className="name">{game.title}</span>
                <span className="value">{formatPlaytime(secs)}</span>
              </button>
            </li>
          ))}
        </ol>
      )}
    </section>
  );
}

const weekLabel = (w: Week) =>
  new Date(w.start * 1000).toLocaleDateString(undefined, { day: "numeric", month: "short" });

/** Weekly playtime from recorded sessions, with a readout per week on hover
 *  or focus (arrows and the D-pad walk the weeks). */
function Activity({ s }: { s: StatsData }) {
  const [hover, setHover] = useState<number | null>(null);
  const max = Math.max(...s.weeks.map((w) => w.secs));

  if (s.sessions === 0) {
    return (
      <div className="activity glass empty-activity">
        <p>
          <b>Nothing recorded yet.</b> Hearth times every session from here on, whether you start a game from Hearth,
          its store or its folder. Your weeks fill in from the next time you play.
        </p>
      </div>
    );
  }

  const shown = hover === null ? null : s.weeks[hover];
  // A month label under the first week that starts in that month. The
  // leading partial month is skipped when the next label would crowd it.
  const monthOf = (i: number) => new Date(s.weeks[i].start * 1000).getMonth();
  const month = (w: Week, i: number) => {
    const starts = i === 0 || monthOf(i - 1) !== monthOf(i);
    const crowded = i === 0 && [1, 2].some((j) => j < s.weeks.length && monthOf(j) !== monthOf(0));
    return starts && !crowded ? new Date(w.start * 1000).toLocaleDateString(undefined, { month: "short" }) : "";
  };

  return (
    <div className="activity glass">
      <div className="activity-head">
        {shown ? (
          <>
            <b>{formatPlaytime(shown.secs)}</b>
            <span>
              Week of {weekLabel(shown)}
              {shown.games > 0 && ` · ${shown.games} ${shown.games === 1 ? "game" : "games"}`}
            </span>
          </>
        ) : (
          <>
            <b>{hours(s.thisMonthSecs)}</b>
            <span>
              this month
              {s.year && ` · ${hours(s.year.secs)} in ${s.year.year} across ${s.year.games} ${s.year.games === 1 ? "game" : "games"}`}
              {s.year?.top && `, most of it ${s.year.top.title}`}
            </span>
          </>
        )}
      </div>
      <div className="weeks" onMouseLeave={() => setHover(null)}>
        <span className="peak">{hours(max)}</span>
        {s.weeks.map((w, i) => (
          <button
            key={w.start}
            className="week"
            data-nav
            data-on={hover === i || undefined}
            onMouseEnter={() => setHover(i)}
            onFocus={() => setHover(i)}
            onBlur={() => setHover(null)}
            aria-label={`Week of ${weekLabel(w)}: ${formatPlaytime(w.secs)}`}
          >
            {w.secs > 0 && (
              <span style={{ height: `${Math.max((w.secs / max) * 100, 2)}%`, ["--i" as string]: i }} />
            )}
            <small>{month(w, i)}</small>
          </button>
        ))}
      </div>
      {s.longest && s.longest.game && (
        <p className="activity-foot">
          Longest session: {formatPlaytime(s.longest.secs)} of {s.longest.game.title} · {s.sessions}{" "}
          {s.sessions === 1 ? "session" : "sessions"} recorded
        </p>
      )}
    </div>
  );
}
