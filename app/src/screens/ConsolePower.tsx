import { useEffect, useRef, useState } from "react";
import { api } from "../lib/api";
import type { NowPlaying } from "../lib/types";
import { Icon } from "../components/Icon";

/**
 * Sleep, lock or shut down from the couch. Shut down asks first, with focus
 * on Cancel, so one stray press can't turn the PC off; a game still running
 * is named there. B steps back, then closes.
 */
export function ConsolePower({ open, onOpen, onClose, playing }: { open: boolean; onOpen: () => void; onClose: () => void; playing: NowPlaying[] }) {
  const [confirm, setConfirm] = useState(false);
  const [problem, setProblem] = useState<string | null>(null);
  const button = useRef<HTMLButtonElement>(null);
  const menu = useRef<HTMLDivElement>(null);
  const running = playing.filter((p) => !p.closed_at).map((p) => p.title);

  const close = () => {
    setConfirm(false);
    setProblem(null);
    onClose();
    button.current?.focus();
  };

  useEffect(() => {
    if (!open) return;
    menu.current?.querySelector<HTMLElement>("[data-autofocus], button")?.focus();
  }, [open, confirm]);

  useEffect(() => {
    if (!open) return;
    const onKey = (e: KeyboardEvent) => {
      if (e.key !== "Escape") return;
      e.preventDefault();
      if (confirm) setConfirm(false);
      else close();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  });

  const run = async (action: "sleep" | "lock" | "shutdown") => {
    setProblem(null);
    try {
      await api.power(action);
      // Back from sleep or the lock screen to where you were.
      if (action !== "shutdown") close();
    } catch (e) {
      setProblem(String(e));
    }
  };

  return (
    <span className="cx-power">
      <button
        ref={button}
        className="cx-exit"
        data-nav
        aria-haspopup="menu"
        aria-expanded={open}
        onClick={() => (open ? close() : onOpen())}
      >
        <Icon name="power" size={16} />
        Power
      </button>
      {open && (
        <div ref={menu} className="menu menu-tv cx-power-menu" role="menu" aria-label="Power">
          {confirm ? (
            <>
              <p className="menu-note">
                <b>Shut down the PC?</b>
                {running.length > 0 && <> {running.join(" and ")} {running.length === 1 ? "is" : "are"} still running and will close. {running.length === 1 ? "Its" : "Their"} time so far is saved.</>}
              </p>
              <button role="menuitem" data-autofocus onClick={() => setConfirm(false)}>
                <Icon name="chevronLeft" />
                Cancel
              </button>
              <button role="menuitem" className="menu-danger" onClick={() => run("shutdown")}>
                Shut down
              </button>
            </>
          ) : (
            <>
              <button role="menuitem" onClick={() => run("sleep")}>
                <Icon name="moon" />
                Sleep
              </button>
              <button role="menuitem" onClick={() => run("lock")}>
                <Icon name="lock" />
                Lock
              </button>
              <button role="menuitem" onClick={() => setConfirm(true)}>
                <Icon name="power" />
                Shut down…
              </button>
            </>
          )}
          {problem && (
            <p className="menu-note error" role="alert">
              {problem}
            </p>
          )}
        </div>
      )}
    </span>
  );
}
