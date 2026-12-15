# Changelog

What changed in each Hearth release, newest first. Each version's section
becomes its GitHub release notes, so the release build won't publish a
version that has no section here.

## 0.5.1

Couch fixes: Power is reachable with the D-pad, and View + Menu opens Hearth
from a minimised window too.

### Fixed

- In the console, the D-pad now reaches Power and Exit: Right from Settings
  goes on along the top bar instead of dropping to the shelves.
- Holding View and Menu now opens the console when Hearth is minimised, and
  Hearth comes to the front over other windows more reliably.
- Holding both stick clicks on some Xbox-style controllers no longer opens
  Hearth.

## 0.5.0

Playing from the couch: the console works properly with a controller, opens
from the controller, and can put the PC to sleep or turn it off. Plus how
much you've played each game lately.

### New

- **Open Hearth from the couch with only a controller.** With Hearth in the
  tray, hold View and Menu for about a second (Create and Options on a
  PlayStation controller, Minus and Plus on a Switch controller) and Hearth
  opens on the console. Nothing happens while a game is being timed.
- **How much you've played each game lately.** A game's panel shows its
  time over the last 7, 14 and 30 days, over a bar for each day; point at a
  bar for that day's time, or press it for the full play history. Stats has
  a Recent playtime list for the same three periods.
- **Power in the console:** Sleep, Lock and Shut down, with only the
  controller. Shut down asks first, starting on Cancel, names any game
  still running, and saves its time before the PC turns off.
- **The console's button hints follow where you are:** on the top menu they
  say left and right change section, on the shelf tabs that they change
  shelf, on a game that A plays it.

### Fixed

- **A controller shows where it is.** Menus, buttons, tabs and dialogs had
  no highlight when moved to with a controller, only game covers did, so
  the game menu couldn't really be used from the couch.
- **The game menu works with a controller in the console:** it's sized for
  the TV, B and left step back out of a submenu instead of closing the whole
  menu, right opens one, and items you can't use are skipped.
- **Moving along the console's shelf tabs changes the shelf**, as the top
  menu changes section, so the games shown always match the highlighted tab.
- **PlayStation, Switch and other non-Xbox controllers count as playing.**
  Time on them was mostly counted as idle, as if you'd stepped away.
- **Focus comes back after a menu or dialog closes**, instead of the next
  arrow or D-pad press jumping to the sidebar.
- **Leaving the console right after opening it** no longer leaves the
  window full screen.
- **Stats' activity weeks** can be read with the keyboard or a controller,
  not just by pointing at them.

### Removed

- **In the console's game menu, the items that need typing or picking a
  file:** Rename, Series and studios, Ways to play, Find on Steam store and
  New collection. They're all still in the desktop view.

## 0.4.5

Epic games show as installed again after Epic's new launcher, and a set of
smaller fixes.

### New

- Nothing.

### Fixed

- **Epic games installed with Epic's new launcher show as installed.**
  Epic's December launcher keeps its list of installed games in a new place
  and removed the old one, so every Epic game showed as not installed.
  Hearth now reads both, with each game's proper name, and its last-played
  date again.
- **A store that can't be read leaves its games as they were**, instead of
  marking them all not installed until the next refresh.
- **A pause doesn't outlast a restart.** A game paused when the PC
  restarted is no longer still paused when you play it again.
- **Starting a game from the taskbar jump list while Hearth is still
  starting** no longer crashes Hearth: the game starts once Hearth is ready.
- **The tray stops showing a game as timed** as soon as it closes.
- **Turning automatic backups off while one is being made** keeps them off.
- **Sizes just under a unit read "1.0 GB"**, not "1000 MB", and "100 GB",
  not "100.0 GB".

### Removed

- Nothing.

## 0.4.4

Play time shows as soon as you close a game, and the Library button keeps
your game in view.

### New

- Nothing.

### Fixed

- **Closing a game stops its clock right away.** "Playing now" kept
  counting for up to 20 seconds after a game closed, while Hearth made sure
  it wasn't a launcher handing over to the game. Now the time stops at the
  moment the game closed and shows as played just now; the session is
  saved as before.
- **Clicking Library while already in it** no longer empties the game
  panel. The game you had selected stays selected.

### Removed

- Nothing.

## 0.4.3

Signing in to Steam works again, removed games come back to your library,
sizes follow a game's folder, and a set of smaller fixes.

### New

- **Deleting a collection asks once.** The first press says what happens
  ("Its games stay in your library") and offers **Delete** or **Cancel**,
  like removing a play session.

### Fixed

- **Signing in to Steam works again.** Steam changed the page Hearth read
  your sign-in from: the window stopped on your Points History and never
  closed, and Steam kept asking you to sign in again. Hearth now takes the
  sign-in from Steam's own sign-in cookie, so the window closes as soon as
  you're in, and Hearth renews it quietly each day.
- **A removed game that's found again comes back to your library**, not to
  Hidden. If its folder is still on disk, it returns on the next scan,
  starting over; hide it again if you like.
- **Sizes follow a game's folder.** When Hearth finds a game's real folder
  (Valorant in Riot's folder), its size is measured again. Sizes of
  installed games are measured once more after this update.
- **Automatic backups happen during long play sessions.** They waited for
  two quiet minutes, which never come while a game is being timed; now an
  hour of changes is backed up anyway.
- **Uninstalling a large folder game no longer freezes the window** while
  it moves to the Recycle Bin.
- **Double-clicking a cover plays the game**, as on list rows and in Jump
  back in. Enter still goes to its Play button.
- **Notice buttons** (Undo, What's new) can be reached with the arrow keys
  and a controller, and a notice waits while one of its buttons is chosen.
- **Picking a tone in Console keeps your highlight colour**, as Settings
  does.

### Removed

- Nothing.

## 0.4.2

Riot games from Epic are timed, folder games are named after the right
folder, and a folder game can be renamed, or removed once it's hidden.
This release replaces 0.4.1, which was withdrawn the day it came out.

### New

- **Rename a game from your game folders.** Right-click it, **Rename…**,
  type the name and press Enter. Its art, description and release date are
  looked up again by the new name, so a folder called "Call of Duty -
  Modern Warfare 2 CR" can find its art once it has the full name. Art you
  picked yourself stays. Store games keep their store's name.
- **Remove a folder game from your library.** Hide it first; then its menu
  has **Remove from library…**, which says what goes (the game and its
  play history in Hearth) before you confirm. The folder on disk isn't
  touched; if the game is still there, it stays hidden. Store games can
  only be hidden, since the store would list them again.

### Fixed

- **Valorant (and other Riot games) from Epic are timed.** Epic installs
  only a small starter for them; the game itself is wherever the Riot
  Client put it, often another drive. Hearth now reads that place from
  Riot's own records, so playing counts, and the game's size, drive and
  folder are the real ones. Folders Epic installed are always left to
  Epic by the game-folder scan, so the starter never shows up as a game
  of its own.
- **Folder games whose program sits in an engine folder are named
  correctly.** Batman: Arkham Asylum showed up as "Binaries", with another
  game's art and description, because its program is in
  `Binaries\`. Hearth now names the game after its own folder and counts
  the whole folder's size. A game already added under the wrong name keeps
  it: rename it.

### Removed

- Nothing.

## 0.4.1

Withdrawn the day it came out: Epic's starter for Valorant could be found
as a second game. Everything in it is in 0.4.2.

## 0.4.0

Hearth's own tray menu, pausing a game's timing, idle time kept apart from
play, a taskbar jump list, and a new icon and look.

### New

- **The tray menu in Hearth's own look.** Right-click the tray icon: the
  game you're playing at the top with its art and its time, your recent
  games with their covers, **Open Hearth** and **Quit Hearth**, and the
  update first when one is ready. Arrow keys move, Enter picks, Esc or a
  click elsewhere closes it. Left-click still opens Hearth. It's light or
  dark like your taskbar (Windows mode), in Hearth's tone.
- **Pause timing.** Pause a game from the tray, its panel or the Console
  view, and the time stops while the game stays open. It picks up again
  by itself as soon as you're back in the game and press anything; there's
  **Resume** too. Paused time shows in History as a gap between two
  sessions.
- **Idle time, kept separate.** A game left open with no keyboard, mouse or
  controller input for 10 minutes, or behind another window for 5 (10 if it
  still shows on another screen), is idle from when you left. Typing in
  Discord or a browser doesn't count as playing. Play picks up again as soon
  as you're back in the game. While idle the game shows **Idle**, and the
  tray icon gets a small pause mark. A game's panel shows the split under
  its total, as in "38h active · 2h idle", once there are 10 minutes of it.
  Locking the screen counts as idle too.
- **Settings › Playtime › Idle time**: **Keep separate**, or **Count as
  play** to count every minute a game is open, as the stores do. A game can
  have its own choice, from its play history.
- The **Playing** status is now **In progress**, with a half-filled dot,
  so it can't be mistaken for a game running now.
- A stopwatch marks the time being counted now, in the tray, the game's
  panel and the Console view, so it can't be taken for a total.
- **Clear all filters at once.** A **Clear** button with a count shows in
  the library toolbar while anything is filtered (search included), and in
  Sort and filter and the "No games match" page. Filters that are on now
  stand out clearly from one the mouse is over; a sort order alone no
  longer lights up Sort and filter.
- **A new icon and a new default look.** The flame is bigger and sits on
  charcoal, with a vermilion heart. The new **Charcoal** tone matches it and
  is the default for new installs: neutral, so your game art carries the
  colour, with vermilion for the highlight. If you used Hearth before,
  your tone stays, and Hearth offers Charcoal once.
- **Taskbar jump list.** Right-click Hearth's taskbar button: your five
  most recent games, each with its own icon, start straight from there,
  and **Console** opens Hearth in the Console view.

### Fixed

- Combining two games you'd never played made them "last played" in 1970,
  and put them in your recent games.
- Separating a version while you played it kept the time, and a pause, on
  the game it left. They go with the version now.
- A restore that failed partway could leave Hearth with an empty library,
  or none at the next start. Your library is now set aside, not deleted,
  until the backup has opened, and comes back if anything goes wrong.
- After an update, Hearth opens as usual, instead of starting the way it
  last started (hidden in the tray, or a game from the jump list again).
- An update check cut off by sleep or a Wi-Fi switch stopped all later
  checks until Hearth restarted.
- Dialogs and menus keep the keyboard and the controller inside them:
  arrows, the D-pad and Tab no longer move to the page behind, and Esc
  still closes them.
- A controller can move the Cover size and colour sliders, and leave them.
- Restoring a backup with a tone that's since been removed left no tone
  chosen, and a backup made in the Console view switched you into it.
- Focus moving with the keyboard or a controller follows Reduce motion.
- The list view's "Playing now" time stayed where it was when the game was
  selected. It counts up now, and Play time includes the session running.
- Combining two versions while one was being timed could stop Hearth
  saving play for every game until the next refresh. The running session
  now carries on under the combined game.
- Restoring a backup: the copy of your library made first now has its own
  dated name (the last three are kept), so restoring that copy to undo a
  restore works. A game being timed is in that copy too.
- Backing up over an earlier backup no longer deletes it before the new one
  is written. Automatic backups write to the folder only after the library
  is copied, so a slow network drive doesn't hold up Hearth.
- A restored backup's game folders are added only after you confirm them,
  like its ways to play.
- **Open Hearth** in the tray menu could freeze Hearth when its window had
  been closed.
- Play now starts the store copy it names: the one played last, else the
  first. Every Play button picks the same version.
- Separating a version takes all of its copies, as the versions panel shows
  them, and the time played since combining goes with it.
- Signing in to a store after Hearth had timed its games no longer counts
  those hours twice.
- The Windows clock going back an hour could stop timing until Hearth
  restarted.
- Installers named like "…Installer.exe" or "…_Setup.exe" in a game's
  folder are no longer timed as play.
- Deleting a session from History also removes the idle time right after
  it.
- An expired Epic sign-in renews by itself again. GOG and Epic try a fresh
  token once before signing you out.
- Signing out of Steam stays signed out after a restart.
- A GOG cover that failed to load once is tried again on the next refresh.
- Store sign-in popups stay on the store's own sites; other links open in
  your browser.
- Uninstalling a folder game that holds another store's games or a watched
  folder is refused.
- Arguments for a shortcut (.lnk) way to play are refused instead of being
  dropped without a word.
- Folders with a comma in their name open correctly.
- Art refreshes no longer run twice at once, and reloads during artwork
  updates are far fewer.
- Moving through games with a controller no longer sends a burst of store
  lookups and folder scans.
- A controller can leave a text field, and close the menu from the "New
  collection" box.
- The controller no longer acts in Hearth while another window has focus.
- The Console view keeps the selected game when a shelf reorders.
- A new cover shows even when an earlier one had failed to load.
- Storage stops measuring when you leave it, and shows an error instead of
  a blank page.
- The tray menu opens even when part of it fails to load.
- Opening a game from Stats scrolls the list view to it.
- Stats and Storage covers use the same fallback as the library.
- The built-in SQLite is updated to fix a security bug.

### Removed

- The plain Windows tray menu, replaced by Hearth's own.

## 0.3.1

Hearth tells you when an update is ready, notices installs by itself, and
the time while you play counts up.

### New

- **Hearth tells you when an update is ready.** A dot on Settings in the
  sidebar (hover it to see which version), and Settings opens with the
  update at the top: what's new in it and **Restart to update**. The tray
  menu puts the restart first while one waits. The console shows it too.
- **"Updated to Hearth 0.x"** after an update, once, with **What's new**
  leading to the release notes. They stay in Settings › Updates, and show
  without internet.
- **Settings › Updates shows every step:** checking, downloading (how
  far along), ready to install, or why a check failed, with **Try
  again**. It says when Hearth last checked, and **Check now** checks
  straight away.

### Better

- **Hearth notices installs by itself.** Come back to its window and it
  checks what's installed: a game restored from the Recycle Bin, or
  installed or uninstalled in its store, shows up without a refresh.
- **F5 refreshes your library**, like Settings › Refresh library.

### Fixed

- **"Playing now" counts up.** A game's panel showed the time once, when
  it opened, and stayed there ("Playing now · 1m" after hours). It now
  updates while you play, and **Played** includes the session still
  running. The same in the Console view. Your time was always recorded
  correctly; only the display was stuck.

### Removed

- **The browser's right-click menu** (Back, Reload, Print, Inspect…), so
  Hearth feels less like a web page. Text boxes keep cut, copy and paste.
- **Browser shortcuts** like Ctrl+R, Ctrl+P and Alt+←, which reloaded,
  printed or left the page by accident.

## 0.3.0

A big one: your library learns what's taking space on your drives,
uninstalls games the right way, treats a game and its remaster as one, and
keeps a history of every session.

### New

- **Storage.** The bottom of Stats now shows how full each drive is, with
  games and everything else marked separately. **Manage storage** lists the
  games on each drive, largest first, with how long since you last played
  each, so the ones to uninstall stand out. Sizes are measured the first
  time you open it; **Measure again** checks them after updates. A drive
  that isn't plugged in keeps its last known sizes.
- **Uninstall.** From a game's ⋯ menu or a Storage row, always through
  whoever installed it, so no store is left thinking the game is still
  there:
  - Steam games: Steam's own uninstall confirmation opens.
  - GOG games: the game's own uninstaller runs.
  - Epic, Xbox and Game Pass games: Hearth opens the Epic launcher or
    Windows' Installed apps and says where to click (neither lets other
    apps uninstall).
  - Games from your own folders: the folder goes to the Recycle Bin, so
    you can get it back.

  Hearth notices when the game is gone and updates the library.
- **Versions of one game.** A game and its remaster or Enhanced edition
  (GTA V and GTA V Enhanced) can be one game in your library, with one
  status, one playtime and one place in your collections. Hearth suggests
  it when two titles differ only by words like Enhanced, Remastered or
  Special Edition, never for a remake, and only combines when you say so.
  Play starts the installed version you played last; the ⌄ menu lists
  each version to play or install. **Versions…** in the game menu combines
  any two games by hand and separates them again, each with its own
  playtime back.
- **Play history.** Click the Played time in a game's panel to see every
  session Hearth timed: totals, the last six months week by week, and each
  session by month. A wrong one, like a game left running overnight, can
  be removed.
- **Sorting.** Sort the library by name, last played, most played,
  recently added, release date or install size. The line under each cover
  shows the value you sorted by. Sort, genres and hidden games share one
  **Sort & filter** menu.
- **Browse by series, developer and publisher.** Collections › Browse
  groups your games by series and studio, looked up automatically, with
  studios under their owners and series under their franchises. Links in a
  game's panel open them. Anything wrong can be fixed by hand with
  **Series and studios…**, and Hearth never undoes your fixes.
- **Favourites** stand out: a ★ beside the name under the cover, first in
  each library section, a ★ chip in the toolbar to show only them, and a
  Favourites shelf in Collections.
- **Tray:** your recent games, and **Stop timing** if Hearth is timing a
  game you've closed.
- Your name and signed-in stores at the foot of the sidebar and on Stats.

### Better

- **Changing artwork** shows a preview of the cover over the background
  before anything is saved. The current picture is always first, marked
  Current. Nothing changes until you press **Save**; Cancel or Esc leaves
  the game as it was.
- **Jump back in** only offers games you can pick up again: not ones
  you've uninstalled, and not ones you've marked Completed or Abandoned.
- **Console view:** Recently played shows installed games first, then the
  rest after a clear gap labelled "Not installed".
- Single choices (the sort order, which way Play starts) show round radio
  marks, so they don't look like boxes you can tick several of.
- The game panel's **Install** row says whether a game is ready to play,
  so "Playing now" can't be confused with the Playing status.
- **Ways to play** explains what they're for: mod loaders, tools,
  launching without the store.
- Settings and Stats sit in the middle of a wide window and fade under the
  window buttons instead of being cut off.

### Fixed

- A game from your own folders that you deleted no longer shows a working
  Play button when its way to play pointed inside the deleted folder.
- A version separated from a combined game gets its artwork straight away
  instead of staying blank.

### Changed

- Storage lives in Stats rather than in the sidebar: you visit it when a
  drive fills up, not every day.
- Jump back in no longer lists uninstalled, completed or abandoned games.
  They're all still in your library; Console's Recently played and Stats
  still include them.
- EA app and Ubisoft Connect are marked "Coming" in Settings: they aren't
  supported yet.

### Good to know

- 0.3.0 adds to your library file (for versions of one game). Nothing is
  removed, and 0.2.1 can still open it if you go back.
- Hearth 0.2.1 offers this update by itself; it installs when you restart
  Hearth. The installer is also on this page.

## 0.2.1

A fix for two buttons that did nothing.

### Fixed

- **Open install folder** (in a game's menu) and **Open error log** (on
  the crash screen) didn't open anything. Windows refused to start
  Explorer without a folder to start in; they work now.

## 0.2.0

Hearth's window behaves like a Windows 11 app, and its colours are yours
to set.

### New

- **Snap Layouts:** hover the Maximize button for Windows' layout flyout,
  as in any Windows 11 app.
- **Seven tones**, each with its own light mode, including three new
  ones: Rosewood, Harbor and Mono. Choose **Dark**, **Light** or **Match
  Windows**, first in Appearance (and in the console's settings).
  Switching cross-fades the whole window.
- **Your own highlight colour:** pick from the tone's own, seven presets
  that work on every tone, or any colour with Hearth's own picker
  (a saturation pad, a hue slider and a hex field). Hearth recolours as you
  drag, and warns you if a colour would be hard to see.

### Better

- In full screen, the Maximize button reads **Exit full screen** and
  leaves it.
- Every tone meets contrast standards for text and the Play button in
  both modes.
- A custom highlight survives switching tones.

## 0.1.2

### New

- **Choose the program a folder game starts.** A game from your own
  folders now says which program Play runs ("Game folder: starts
  game.exe"), and you can pick another one in its folder, such as single
  player instead of multiplayer. Rescans keep your choice.

### Fixed

- **Games that need administrator rights start.** Call of Duty: Modern
  Warfare Remastered's single player, for one, failed to start; such
  games now show Windows' usual permission prompt.

## 0.1.1

The first release: one library for the games you own everywhere.

### What Hearth does

- **Every store in one library:** Steam, Epic, GOG, Xbox and Game Pass,
  and games in folders you choose. Installed and not-installed games side
  by side; the same game on two stores is one game.
- **Sign in to each store** for the games you own but haven't installed,
  their playtime and their artwork. Sign-ins are kept in Windows'
  credential store, never in the library file.
- **Play or install** through each store's own app, or your own way: a
  script, a mod loader or another program, set as the default if you like.
- **Playtime, however you start a game.** Hearth runs in the tray and
  times every session, from Hearth, the store or the game's folder. It
  also reads store totals and some games' save files, and doesn't count
  time the PC was asleep.
- **The library:** large covers with Jump back in above, search, store
  filters, an adjustable cover size, a random game, and hiding games you
  never want to see (kept hidden across syncs). Hidden games open from
  Settings.
- **A game's panel:** description, release date, studio, genres, install
  folder and size, and a right-click menu on every game.
- **Artwork:** store art, or community art from SteamGridDB with your own
  key, and a picker to choose.
- **Statuses and collections:** Playing, Backlog, Completed and Abandoned,
  and collections of your own, on a Collections page.
- **Stats:** total playtime, most played, weekly activity, and breakdowns
  by store and status.
- **Three views:** covers, a list, and a full-screen Console view for the
  couch and a controller.
- **Drives:** games on a drive that's unplugged show "Drive not
  connected", and Hearth rescans when drives come and go.
- **Backups:** the whole library in one file you can keep anywhere, and
  automatic backups after changes.
- **Installer and updates:** installs for you alone, starts with Windows,
  and updates itself from GitHub.
- Follows Windows' transparency and contrast settings, and shows a way out
  (with an error log) instead of a blank window if something breaks.

### Good to know

- GOG and Xbox installs are found without signing in, but haven't been
  tried on a real installed game yet.
