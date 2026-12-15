import { useEffect, useState } from "react";
import { api } from "./api";
import type { PlaySession } from "./types";

// Every recorded session, shared: the game panel asks on every selection,
// and arrowing through covers mustn't read the whole table each step.
let cached: { at: number; p: Promise<PlaySession[]> } | null = null;
const FRESH_MS = 60_000;

/** Forget the shared copy: a session was saved or removed. */
export function sessionsChanged() {
  cached = null;
}

/** All sessions, checked again whenever `key` changes.
 *  shortcut: a copy under a minute old is reused, so a sitting that just
 *  ended can take up to a minute to show; push a "session saved" event if
 *  that ever matters. */
export function useSessions(key: unknown): PlaySession[] | null {
  const [sessions, setSessions] = useState<PlaySession[] | null>(null);
  useEffect(() => {
    let live = true;
    if (!cached || Date.now() - cached.at > FRESH_MS) cached = { at: Date.now(), p: api.playSessions() };
    const mine = cached;
    mine.p.then(
      (s) => live && setSessions(s),
      () => {
        // Not shown: the panel just goes without its recent figures.
        if (cached === mine) cached = null;
      },
    );
    return () => {
      live = false;
    };
  }, [key]);
  return sessions;
}
