import { useState } from "react";
import { formatPlaytime } from "../lib/format";
import { RECENT_WINDOWS } from "../lib/history";

const dayName = (daysAgo: number) => {
  if (daysAgo === 0) return "Today";
  if (daysAgo === 1) return "Yesterday";
  const d = new Date();
  d.setDate(d.getDate() - daysAgo);
  return d.toLocaleDateString(undefined, { weekday: "short", day: "numeric", month: "short" });
};

/**
 * One game's last month: what it added up to over a week, two and thirty
 * days, over a bar per day. Bars, not a curve: most days are empty, and a
 * line between two evenings would draw play that never happened.
 */
export function RecentPlay({ daily, onOpen }: { daily: number[]; onOpen: () => void }) {
  const [hover, setHover] = useState<number | null>(null);
  const peak = Math.max(...daily);
  if (peak === 0) return null;
  const last = (n: number) => daily.slice(-n).reduce((a, b) => a + b, 0);
  const ago = (i: number) => daily.length - 1 - i;

  return (
    <section className="recent-play" aria-label={`Played in the last ${daily.length} days`}>
      <div className="recent-figures">
        {RECENT_WINDOWS.map((n) => (
          <div key={n}>
            <span>Last {n} days</span>
            <b>{last(n) > 0 ? formatPlaytime(last(n)) : "None"}</b>
          </div>
        ))}
      </div>
      <button
        className="recent-days"
        data-nav
        title="Every session, by month"
        aria-label={`${formatPlaytime(last(daily.length))} over ${daily.length} days. Open play history`}
        onMouseLeave={() => setHover(null)}
        onClick={onOpen}
      >
        {daily.map((secs, i) => (
          <span key={i} data-on={hover === i || undefined} onMouseEnter={() => setHover(i)}>
            {secs > 0 && <i style={{ height: `${Math.max((secs / peak) * 100, 8)}%` }} />}
          </span>
        ))}
      </button>
      <p className="recent-caption" aria-hidden>
        {hover === null ? (
          <>
            <span>{daily.length} days ago</span>
            <span>Today</span>
          </>
        ) : (
          <span>
            {dayName(ago(hover))}: {daily[hover] > 0 ? formatPlaytime(daily[hover]) : "not played"}
          </span>
        )}
      </p>
    </section>
  );
}
