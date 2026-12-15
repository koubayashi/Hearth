import { useEffect, useLayoutEffect, useRef, useState } from "react";
import { createPortal } from "react-dom";
import { api } from "../lib/api";
import type { Collection, Game, GameStatus, Via } from "../lib/types";
import { defaultWay, folderGone, folderProgram, storeName } from "../lib/ways";
import { STATUSES, STORE_LABEL } from "../lib/types";
import { Icon, type IconName } from "./Icon";
import { openUninstall } from "./Uninstall";
import { openVersions } from "./Versions";
import { versionEntry, versionsOf } from "../lib/versions";

/** What up and down move between: never a disabled item. */
const ITEMS = "button:not(:disabled), input";

export type PanelAction = "artwork" | "match" | "ways" | "smart" | "history";

/**
 * The one menu for a game: right-click, Menu key or controller Y on a cover,
 * and the poster's "More options" button. Kept short: statuses are one
 * compact picker, and the store and folder links share a submenu.
 */
export function GameMenu({
  game,
  x,
  y,
  anchor,
  onClose,
  onPrimary,
  onToggleFavorite,
  onToggleHidden,
  onPanel,
  start = "main",
  tv = false,
}: {
  /** Sized for the console: read from a couch, worked with a controller. */
  tv?: boolean;
  /** "play" opens straight on the ways to play (the arrow beside Play). */
  start?: "main" | "play";
  game: Game;
  x: number;
  y: number;
  /** Open above this element, right-aligned to it, instead of at x/y. */
  anchor?: DOMRect;
  onClose: () => void;
  onPrimary: (g: Game, via?: Via) => void;
  onToggleFavorite: (g: Game) => void;
  onToggleHidden: (g: Game) => void;
  /** Opens a picker in the game panel. */
  onPanel: (action: PanelAction) => void;
}) {
  const ref = useRef<HTMLDivElement>(null);
  const [pos, setPos] = useState({ x, y });
  type View = "main" | "collections" | "open" | "play" | "rename" | "remove";
  const [view, setView] = useState<View>(start);
  // The step we came back from, so focus lands on the item that opened it.
  const cameFrom = useRef<View | null>(null);
  const goBack = () => {
    cameFrom.current = view;
    setView("main");
  };
  const [name, setName] = useState(game.title);
  // Found in a game folder, listed by no store: only these can be renamed or removed.
  const folderOnly = game.entries.length > 0 && game.entries.every((e) => e.store === "manual");

  // Keep the menu on screen near the pointer.
  useLayoutEffect(() => {
    const el = ref.current;
    if (!el) return;
    const r = el.getBoundingClientRect();
    const want = anchor ? { x: anchor.right - r.width, y: anchor.top - r.height - 6 } : { x, y };
    setPos({
      x: Math.max(8, Math.min(want.x, window.innerWidth - r.width - 8)),
      y: Math.max(8, Math.min(want.y, window.innerHeight - r.height - 8)),
    });
    const opener = cameFrom.current ? el.querySelector<HTMLElement>(`[data-step="${cameFrom.current}"]`) : null;
    cameFrom.current = null;
    // Never a disabled item ("Drive not connected"): focus would stay behind the menu.
    (opener ?? el.querySelector<HTMLElement>("[data-autofocus]") ?? el.querySelector<HTMLElement>(ITEMS))?.focus();
  }, [x, y, anchor, view]);

  useEffect(() => {
    const close = (e: MouseEvent) => !ref.current?.contains(e.target as Node) && onClose();
    // B or Escape steps back out of a submenu first, then closes.
    const esc = (e: KeyboardEvent) => {
      if (e.key !== "Escape") return;
      if (view === start) onClose();
      else goBack();
    };
    window.addEventListener("mousedown", close);
    window.addEventListener("keydown", esc);
    window.addEventListener("blur", onClose);
    return () => {
      window.removeEventListener("mousedown", close);
      window.removeEventListener("keydown", esc);
      window.removeEventListener("blur", onClose);
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [onClose, view, start]);

  const store = storeName(game);
  const run = (f: () => void) => () => {
    onClose();
    f();
  };
  const item = (icon: IconName, label: string, f: () => void, hint?: string) => (
    <button role="menuitem" onClick={run(f)} className={hint ? "has-hint" : undefined}>
      <Icon name={icon} />
      {hint ? (
        <span className="menu-two">
          {label}
          <small>{hint}</small>
        </span>
      ) : (
        label
      )}
    </button>
  );
  const setStatus = (s: GameStatus | null) => api.setStatus(game.id, s);
  const sub = (icon: IconName, label: string, to: "collections" | "open" | "play") => (
    <button role="menuitem" aria-haspopup="menu" data-step={to} onClick={() => setView(to)}>
      <Icon name={icon} />
      {label}
      <Icon name="chevronRight" size={15} className="sub-arrow" />
    </button>
  );
  // Opens a step inside the menu instead of closing it.
  const step = (icon: IconName, label: string, to: "rename" | "remove") => (
    <button role="menuitem" data-step={to} onClick={() => setView(to)}>
      <Icon name={icon} />
      {label}
    </button>
  );
  const rename = () => {
    const t = name.trim();
    if (t && t !== game.title) api.renameGame(game.id, t);
    onClose();
  };
  const back = (
    <button role="menuitem" onClick={goBack}>
      <Icon name="chevronLeft" />
      Back
    </button>
  );

  // Rendered at the page root so no panel can clip or offset it.
  return createPortal(
    <div
      ref={ref}
      className={`menu context-menu${tv ? " menu-tv" : ""}`}
      role="menu"
      aria-label={`${game.title} options`}
      style={{ left: pos.x, top: pos.y }}
      onContextMenu={(e) => e.preventDefault()}
      onKeyDown={(e) => {
        // Arrow keys move through the menu, not the library behind it.
        const active = document.activeElement as HTMLElement | null;
        if (e.key === "ArrowDown" || e.key === "ArrowUp") {
          e.preventDefault();
          e.stopPropagation();
          const items = [...(ref.current?.querySelectorAll<HTMLElement>(ITEMS) ?? [])];
          const i = items.indexOf(active!);
          const next = e.key === "ArrowDown" ? (i + 1) % items.length : (i - 1 + items.length) % items.length;
          items[next]?.focus();
          items[next]?.scrollIntoView({ block: "nearest" });
        } else if (e.key === "ArrowRight" && active?.getAttribute("aria-haspopup") === "menu") {
          // Right opens a submenu, Left comes back out, as in any menu.
          e.preventDefault();
          e.stopPropagation();
          active.click();
        } else if (e.key === "ArrowLeft" && view !== start && !active?.closest(".status-pick")) {
          e.preventDefault();
          e.stopPropagation();
          goBack();
        }
      }}
    >
      {view === "play" ? (
        <PlayView game={game} back={start === "play" ? null : back} item={item} run={run} onPrimary={onPrimary} onPanel={onPanel} tv={tv} />
      ) : view === "collections" ? (
        <CollectionsView game={game} back={back} tv={tv} />
      ) : view === "open" ? (
        <>
          {back}
          <hr />
          {item("external", `Open ${store} page`, () => api.openStorePage(game.id))}
          {game.installed && item("folder", "Open install folder", () => api.openInstallFolder(game.id))}
          {!tv && item("search", "Find on Steam store…", () => onPanel("match"))}
        </>
      ) : view === "rename" ? (
        <>
          {back}
          <hr />
          <form
            className="menu-new"
            onSubmit={(e) => {
              e.preventDefault();
              rename();
            }}
          >
            <input
              data-autofocus
              className="text-input"
              aria-label="Game name"
              value={name}
              onChange={(e) => setName(e.target.value)}
              onFocus={(e) => e.target.select()}
              // Typing stays in the box; up, down and Escape still work the menu.
              onKeyDown={(e) => {
                if (e.key !== "ArrowUp" && e.key !== "ArrowDown" && e.key !== "Escape") e.stopPropagation();
              }}
            />
          </form>
          <p className="menu-note">Art and details are looked up again by this name. Art you picked yourself stays.</p>
        </>
      ) : view === "remove" ? (
        <>
          {back}
          <hr />
          <p className="menu-note">
            {game.title} and its play history leave Hearth for good. Its folder isn't touched: while it's there, the game
            comes back to your library on the next scan, starting over.
          </p>
          <button role="menuitem" className="menu-danger" onClick={run(() => api.removeGame(game.id))}>
            Remove from library
          </button>
        </>
      ) : (
        <>
          {game.offline_drive ? (
            <button role="menuitem" disabled>
              <Icon name="folder" />
              Drive {game.offline_drive} not connected
            </button>
          ) : folderGone(game) ? (
            <button role="menuitem" disabled>
              <Icon name="folder" />
              Not installed
            </button>
          ) : (
            item(
              defaultWay(game) || game.installed ? "play" : "download",
              defaultWay(game) ? `Play with ${defaultWay(game)!.name}` : game.installed ? "Play" : `Install from ${store}`,
              () => onPrimary(game),
            )
          )}
          {game.launch_options.length > 0 && sub("play", "Play another way", "play")}
          {item("star", game.favorite ? "Remove from favourites" : "Add to favourites", () => onToggleFavorite(game))}
          <hr />
          {/* Pressing the current status again clears it. */}
          <div className="status-pick" role="group" aria-label="Status">
            {STATUSES.map((s) => (
              <button
                key={s.id}
                role="menuitemradio"
                aria-checked={game.status === s.id}
                onClick={run(() => setStatus(game.status === s.id ? null : s.id))}
              >
                <span className={`status-dot ${s.id}`} />
                {s.label}
              </button>
            ))}
          </div>
          <hr />
          {sub("collections", "Add to collection", "collections")}
          {/* The console leaves out what needs typing or a file picker: a
              controller can't, and the desktop view is one press away. */}
          {folderOnly && !tv && step("pencil", "Rename…", "rename")}
          {item("library", "Change artwork…", () => onPanel("artwork"))}
          {!tv && item("collections", "Series and studios…", () => onPanel("smart"))}
          {item("stats", "Play history…", () => onPanel("history"))}
          {item("collections", "Versions…", () => openVersions(game), versionsOf(game).length === 0 ? "Combine with a remaster or edition" : undefined)}
          {/* Until a game has one, say what they are for: mods are the usual reason. */}
          {!tv && item("sliders", "Ways to play…", () => onPanel("ways"), game.launch_options.length === 0 ? "Mods, tools, other programs" : undefined)}
          {sub("external", "Store and files", "open")}
          <hr />
          {item(game.hidden ? "eye" : "hidden", game.hidden ? "Show in library" : "Hide from library", () => onToggleHidden(game))}
          {/* Hidden first, so a stray click in the library can't erase a game's history. */}
          {game.hidden && folderOnly && step("trash", "Remove from library…", "remove")}
          {game.installed && item("trash", "Uninstall…", () => openUninstall(game))}
        </>
      )}
    </div>,
    document.body,
  );
}

/** Every way to start this game; the one the Play button uses is ticked. */
function PlayView({
  game,
  back,
  item,
  run,
  onPrimary,
  onPanel,
  tv,
}: {
  game: Game;
  back: React.ReactNode;
  tv: boolean;
  /** Closes the menu, then does the thing. */
  run: (f: () => void) => () => void;
  item: (icon: IconName, label: string, f: () => void, hint?: string) => React.ReactNode;
  onPrimary: (g: Game, via?: Via) => void;
  onPanel: (action: PanelAction) => void;
}) {
  const fallback = defaultWay(game);
  const choice = (key: string, label: string, on: boolean, via: Via, disabled = false) => (
    <button key={key} role="menuitemradio" aria-checked={on} disabled={disabled} onClick={run(() => onPrimary(game, via))}>
      <span className="radio-dot" aria-hidden />
      {label}
    </button>
  );
  const store = storeName(game);
  const program = folderProgram(game);
  const versions = versionsOf(game);
  return (
    <>
      {back}
      {back && <hr />}
      {versions.length > 0 && (
        <>
          <div className="menu-label">Versions</div>
          {versions.map((v) => {
            const e = versionEntry(v);
            return item(
              v.installed ? "play" : "download",
              v.installed ? `Play ${v.label}` : `Install ${v.label} from ${STORE_LABEL[e.store]}`,
              () => onPrimary(game, { kind: "entry", id: e.id }),
            );
          })}
          {item("collections", "Versions…", () => openVersions(game))}
          {game.launch_options.length > 0 && <hr />}
        </>
      )}
      {(versions.length === 0 || game.launch_options.length > 0) && (
        <>
      <div className="menu-label">The Play button starts</div>
      {choice(
        "store",
        game.offline_drive
          ? `${store}: drive ${game.offline_drive} not connected`
          : program
            ? `Play ${program.name}`
            : game.installed
            ? `Play with ${store}`
            : storeName(game) === "Manual"
              ? "Game folder: not installed"
              : `Install from ${store}`,
        fallback === null,
        { kind: "store" },
        !!game.offline_drive || (!game.installed && storeName(game) === "Manual"),
      )}
      {game.launch_options.map((o) => choice(String(o.id), `Play with ${o.name}`, o.is_default, { kind: "option", id: o.id }))}
      {!tv && (
        <>
          <hr />
          {item("sliders", "Ways to play…", () => onPanel("ways"))}
        </>
      )}
        </>
      )}
    </>
  );
}

/** Tick the collections a game belongs to, or start a new one. */
function CollectionsView({ game, back, tv }: { game: Game; back: React.ReactNode; tv: boolean }) {
  const [list, setList] = useState<Collection[] | null>(null);
  const [member, setMember] = useState<number[]>(game.collections);
  const [name, setName] = useState("");

  useEffect(() => {
    api.listCollections().then(setList);
  }, []);

  const toggle = async (c: Collection) => {
    const on = !member.includes(c.id);
    await api.setInCollection(c.id, game.id, on);
    setMember((m) => (on ? [...m, c.id] : m.filter((x) => x !== c.id)));
  };
  const create = async () => {
    if (!name.trim()) return;
    const id = await api.createCollection(name);
    await api.setInCollection(id, game.id, true);
    setMember((m) => [...m, id]);
    setList(await api.listCollections());
    setName("");
  };

  return (
    <>
      {back}
      <hr />
      {list?.length === 0 && <div className="menu-label">{tv ? "No collections yet. Make one in the desktop view." : "No collections yet"}</div>}
      {list?.map((c) => (
        <button key={c.id} role="menuitemcheckbox" aria-checked={member.includes(c.id)} onClick={() => toggle(c)}>
          <span className="check-box">{member.includes(c.id) && <Icon name="check" size={13} />}</span>
          {c.name}
        </button>
      ))}
      {!tv && <hr />}
      {!tv && (
      <form
        className="menu-new"
        onSubmit={(e) => {
          e.preventDefault();
          create();
        }}
      >
        <input
          className="text-input"
          placeholder="New collection…"
          aria-label="New collection name"
          value={name}
          onChange={(e) => setName(e.target.value)}
          // Typing stays in the box; up, down and Escape still work the menu.
          onKeyDown={(e) => {
            if (e.key !== "ArrowUp" && e.key !== "ArrowDown" && e.key !== "Escape") e.stopPropagation();
          }}
        />
      </form>
      )}
    </>
  );
}
