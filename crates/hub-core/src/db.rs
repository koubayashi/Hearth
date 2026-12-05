use std::collections::HashMap;
use std::path::{Path, PathBuf};

use rusqlite::{params, Connection, OpenFlags, OptionalExtension};

use crate::model::*;
use crate::playtime::merged_secs;

#[derive(Debug, thiserror::Error)]
pub enum DbError {
    #[error(transparent)]
    Sqlite(#[from] rusqlite::Error),
    #[error("unknown store id in database: {0}")]
    BadStore(String),
    #[error("That file isn't a Hearth backup.")]
    NotABackup,
    #[error("That backup comes from a newer version of Hearth. Update Hearth first.")]
    BackupTooNew,
    #[error(transparent)]
    Io(#[from] std::io::Error),
    /// Something the user asked for that can't be done, said plainly.
    #[error("{0}")]
    Invalid(String),
}

pub type Result<T> = std::result::Result<T, DbError>;

/// Time the tracker recorded: game id, the store entry it ran from (when
/// known), start, end.
pub type Span = (i64, Option<i64>, i64, i64);

/// Ordered schema migrations; index + 1 is the `user_version` it produces.
const MIGRATIONS: &[&str] = &[
    include_str!("../migrations/001_init.sql"),
    include_str!("../migrations/002_details.sql"),
    include_str!("../migrations/003_active_sessions.sql"),
    include_str!("../migrations/004_art_source.sql"),
    include_str!("../migrations/005_saves.sql"),
    include_str!("../migrations/006_status.sql"),
    include_str!("../migrations/007_launch_options.sql"),
    include_str!("../migrations/008_save_playtime.sql"),
    include_str!("../migrations/009_folder_exe.sql"),
    include_str!("../migrations/010_store_art.sql"),
    include_str!("../migrations/011_smart.sql"),
    include_str!("../migrations/012_smart_again.sql"),
    include_str!("../migrations/013_smart_compilations.sql"),
    include_str!("../migrations/014_versions.sql"),
    include_str!("../migrations/015_idle.sql"),
    include_str!("../migrations/016_idle_entry.sql"),
    include_str!("../migrations/017_remeasure_sizes.sql"),
];

pub struct Db {
    conn: Connection,
}

impl Db {
    pub fn open(path: &Path) -> Result<Self> {
        Self::init(Connection::open(path)?)
    }

    pub fn open_in_memory() -> Result<Self> {
        Self::init(Connection::open_in_memory()?)
    }

    fn init(conn: Connection) -> Result<Self> {
        // trusted_schema off: a library file from elsewhere (a restored
        // backup) can't run functions from inside its own schema.
        conn.execute_batch("PRAGMA journal_mode = WAL; PRAGMA foreign_keys = ON; PRAGMA trusted_schema = OFF;")?;
        // Read as i64: rusqlite has no usize conversion. A negative version
        // (only a damaged file) upgrades from the start and fails loudly.
        let version = usize::try_from(conn.query_row::<i64, _, _>("PRAGMA user_version", [], |r| r.get(0))?).unwrap_or(0);
        let mut conn = conn;
        // Each step with its version number in one transaction: Hearth killed
        // halfway leaves the library as it was, to upgrade again next time.
        for (i, sql) in MIGRATIONS.iter().enumerate().skip(version) {
            let tx = conn.transaction()?;
            tx.execute_batch(sql)?;
            tx.pragma_update(None, "user_version", (i + 1) as i64)?;
            tx.commit()?;
        }
        Ok(Self { conn })
    }

    /// Writes a complete, consistent copy of the library to `dest` (safe while
    /// Hearth runs: SQLite takes a snapshot), with `meta` such as the game
    /// folders and appearance settings stored inside it. Sign-ins are never in
    /// the library, so never in a backup.
    pub fn backup_to(&self, dest: &Path, meta: &[(&str, &str)]) -> Result<()> {
        // Written beside `dest` and moved over it once complete: a failure
        // (a full disk) leaves the backup that was there before.
        let mut tmp = dest.as_os_str().to_owned();
        tmp.push(".tmp");
        let tmp = PathBuf::from(tmp);
        let write = || -> Result<()> {
            if tmp.exists() {
                std::fs::remove_file(&tmp)?;
            }
            self.conn.execute("VACUUM INTO ?1", [tmp.to_string_lossy()])?;
            let copy = Connection::open(&tmp)?;
            copy.execute_batch("CREATE TABLE backup_meta (key TEXT PRIMARY KEY, value TEXT NOT NULL);")?;
            for (k, v) in meta {
                copy.execute("INSERT INTO backup_meta (key, value) VALUES (?1, ?2)", [k, v])?;
            }
            drop(copy);
            std::fs::rename(&tmp, dest)?;
            Ok(())
        };
        write().inspect_err(|_| {
            let _ = std::fs::remove_file(&tmp);
        })
    }

    /// How many rows Hearth has written since the library was opened: a cheap
    /// way to tell whether anything changed since the last automatic backup.
    pub fn changes(&self) -> u64 {
        self.conn.total_changes()
    }

    /// Drops a restored backup's settings table; the library doesn't need it.
    pub fn forget_backup_meta(&self) -> Result<()> {
        self.conn.execute_batch("DROP TABLE IF EXISTS backup_meta;")?;
        Ok(())
    }

    /// Makes a restored backup safe to use as the library. A backup is a
    /// file anyone with access to its folder (often a synced cloud folder)
    /// could have made, so nothing in it may run anything by itself:
    /// - triggers and views go (Hearth's own schema has none), so the file
    ///   can't rewrite what Hearth writes;
    /// - folder games count as not installed until the folder scan finds
    ///   their program again, so Play never starts a program only the backup
    ///   names;
    /// - ways to play are taken out and returned, for the user to confirm
    ///   before they go back ([`Db::put_back_launch_options`]).
    pub fn quarantine_restored(&self) -> Result<Vec<LaunchOption>> {
        let foreign: Vec<(String, String)> = {
            let mut stmt = self.conn.prepare("SELECT type, name FROM sqlite_master WHERE type IN ('trigger', 'view')")?;
            let rows = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?;
            rows.collect::<rusqlite::Result<_>>()?
        };
        for (kind, name) in foreign {
            let kind = if kind == "trigger" { "TRIGGER" } else { "VIEW" };
            self.conn.execute_batch(&format!("DROP {kind} IF EXISTS \"{}\";", name.replace('"', "\"\"")))?;
        }
        self.conn.execute("UPDATE store_entries SET installed = 0 WHERE store = ?1", [StoreId::Manual.as_str()])?;
        let ways = {
            let mut stmt = self.conn.prepare(
                "SELECT id, game_id, name, path, args, working_dir, is_default FROM launch_options ORDER BY id",
            )?;
            let rows = stmt.query_map([], launch_option_row)?;
            rows.collect::<rusqlite::Result<Vec<_>>>()?
        };
        self.conn.execute("DELETE FROM launch_options", [])?;
        Ok(ways)
    }

    /// Puts back ways to play the user confirmed after a restore, as they were.
    pub fn put_back_launch_options(&self, ways: &[LaunchOption]) -> Result<()> {
        for w in ways {
            self.conn.execute(
                "INSERT OR REPLACE INTO launch_options (id, game_id, name, path, args, working_dir, is_default)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                params![w.id, w.game_id, w.name, w.path, w.args, w.working_dir, w.is_default],
            )?;
        }
        Ok(())
    }

    /// The settings stored in a backup, after checking it is one Hearth can open.
    pub fn read_backup(path: &Path) -> Result<HashMap<String, String>> {
        let c = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)
            .map_err(|_| DbError::NotABackup)?;
        c.execute_batch("PRAGMA trusted_schema = OFF;").map_err(|_| DbError::NotABackup)?;
        let version: i64 = c.query_row("PRAGMA user_version", [], |r| r.get(0)).map_err(|_| DbError::NotABackup)?;
        if version < 1 {
            return Err(DbError::NotABackup);
        }
        if version > MIGRATIONS.len() as i64 {
            return Err(DbError::BackupTooNew);
        }
        let mut stmt = c.prepare("SELECT key, value FROM backup_meta").map_err(|_| DbError::NotABackup)?;
        let rows = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?;
        let meta: HashMap<String, String> = rows.collect::<rusqlite::Result<_>>()?;
        // The library itself must be there too.
        c.query_row("SELECT COUNT(*) FROM games", [], |r| r.get::<_, i64>(0)).map_err(|_| DbError::NotABackup)?;
        Ok(meta)
    }

    /// Apply one provider's results. Entries the store no longer reports are
    /// kept (they may simply need a login to show up) but marked uninstalled.
    pub fn sync_store(&mut self, store: StoreId, entries: &[GameEntry], now: i64) -> Result<()> {
        self.sync_entries(store, entries, now, true)
    }

    /// Only what's installed on this PC, from a quick local scan: entries
    /// gain or lose their install, new installs become games, and the store
    /// totals and dates (which only the full sync knows) are left alone.
    /// Returns whether anything changed.
    pub fn sync_installed(&mut self, store: StoreId, installed: &[GameEntry], now: i64) -> Result<bool> {
        let before = self.install_state(store)?;
        self.sync_entries(store, installed, now, false)?;
        Ok(self.install_state(store)? != before)
    }

    /// Every entry of a store with its install state, to tell whether a scan changed anything.
    fn install_state(&self, store: StoreId) -> Result<Vec<(i64, bool, Option<String>)>> {
        let mut stmt = self
            .conn
            .prepare("SELECT id, installed, install_dir FROM store_entries WHERE store = ?1 ORDER BY id")?;
        let rows = stmt.query_map([store.as_str()], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    fn sync_entries(&mut self, store: StoreId, entries: &[GameEntry], now: i64, full: bool) -> Result<()> {
        let tx = self.conn.transaction()?;
        tx.execute(
            "UPDATE store_entries SET installed = 0 WHERE store = ?1",
            [store.as_str()],
        )?;
        for e in entries {
            let found: Option<(i64, Option<String>)> = tx
                .query_row(
                    "SELECT id, install_dir FROM store_entries WHERE store = ?1 AND store_game_id = ?2",
                    params![store.as_str(), e.store_game_id],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .optional()?;
            // Installed somewhere else now (or Hearth found the real folder,
            // like Riot's for Valorant): the saved size was of the old folder.
            if let Some((id, old)) = &found {
                if e.install_dir.is_some() && e.install_dir != *old {
                    tx.execute(
                        "UPDATE games SET install_size = NULL WHERE id = (SELECT game_id FROM store_entries WHERE id = ?1)",
                        [id],
                    )?;
                }
            }
            let existing = found.map(|(id, _)| id);
            match existing {
                Some(id) if !full => {
                    tx.execute(
                        "UPDATE store_entries SET installed = ?2, install_dir = ?3 WHERE id = ?1",
                        params![id, e.installed, e.install_dir],
                    )?;
                }
                Some(id) => {
                    tx.execute(
                        // Stores like Epic report a total but no date: when the
                        // total grows between syncs, the game was played since.
                        &format!("UPDATE store_entries SET installed = ?2, install_dir = ?3,
                            store_last_played = COALESCE(?5,
                                CASE WHEN store_playtime_secs IS NOT NULL AND ?4 > store_playtime_secs
                                     THEN ?6 ELSE store_last_played END),
                            store_playtime_secs = COALESCE(?4, store_playtime_secs),
                            store_baseline_secs = COALESCE(store_baseline_secs, MAX(0, ?4 - {})),
                            title = ?7
                         WHERE id = ?1",
                            hub_secs_sql("store_entries.game_id")
                        ),
                        params![
                            id,
                            e.installed,
                            e.install_dir,
                            e.store_playtime_secs,
                            e.store_last_played,
                            now,
                            e.title
                        ],
                    )?;
                }
                None => {
                    let norm = normalize_title(&e.title);
                    // Same title on another store, or the title of a game
                    // the user combined into another (a second store's copy
                    // of GTA V Enhanced joins the combined GTA V).
                    let game_id: Option<i64> = tx
                        .query_row(
                            "SELECT id FROM games WHERE norm_title = ?1
                             UNION ALL SELECT game_id FROM title_aliases WHERE norm_title = ?1
                             LIMIT 1",
                            [&norm],
                            |r| r.get(0),
                        )
                        .optional()?;
                    let game_id = match game_id {
                        Some(id) => id,
                        None => {
                            tx.execute(
                                "INSERT INTO games (title, norm_title, added_at) VALUES (?1, ?2, ?3)",
                                params![e.title, norm, now],
                            )?;
                            tx.last_insert_rowid()
                        }
                    };
                    tx.execute(
                        &format!(
                            "INSERT INTO store_entries (game_id, store, store_game_id, installed,
                                install_dir, store_playtime_secs, store_baseline_secs, store_last_played, title)
                             VALUES (?1, ?2, ?3, ?4, ?5, ?6, MAX(0, ?6 - {}), ?7, ?8)",
                            hub_secs_sql("?1")
                        ),
                        params![
                            game_id,
                            store.as_str(),
                            e.store_game_id,
                            e.installed,
                            e.install_dir,
                            e.store_playtime_secs,
                            e.store_last_played,
                            e.title
                        ],
                    )?;
                }
            }
        }
        // A game the store no longer reports, on a drive that IS connected, was
        // uninstalled: forget its folder. On a drive that isn't connected, keep
        // it, so the game shows as "drive not connected" until the drive is back.
        let stale: Vec<(i64, String)> = {
            let mut stmt = tx.prepare(
                "SELECT id, install_dir FROM store_entries
                 WHERE store = ?1 AND installed = 0 AND install_dir IS NOT NULL",
            )?;
            let rows = stmt.query_map([store.as_str()], |r| Ok((r.get(0)?, r.get(1)?)))?;
            rows.collect::<rusqlite::Result<_>>()?
        };
        let mut drives = Drives::default();
        for (id, dir) in stale {
            if drives.present(&dir) {
                tx.execute("UPDATE store_entries SET install_dir = NULL WHERE id = ?1", [id])?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    /// Hide or unhide every store entry of a game. Stored by (store, id) so a
    /// re-sync never brings a hidden game back.
    pub fn set_game_hidden(&mut self, game_id: i64, hidden: bool) -> Result<()> {
        let tx = self.conn.transaction()?;
        let keys: Vec<(String, String)> = {
            let mut stmt =
                tx.prepare("SELECT store, store_game_id FROM store_entries WHERE game_id = ?1")?;
            let rows = stmt.query_map([game_id], |r| Ok((r.get(0)?, r.get(1)?)))?;
            rows.collect::<rusqlite::Result<_>>()?
        };
        for (store, id) in keys {
            if hidden {
                tx.execute(
                    "INSERT OR IGNORE INTO hidden (store, store_game_id) VALUES (?1, ?2)",
                    params![store, id],
                )?;
            } else {
                tx.execute(
                    "DELETE FROM hidden WHERE store = ?1 AND store_game_id = ?2",
                    params![store, id],
                )?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    /// Whether every entry of a game is a folder game (no store lists it).
    fn folder_only(tx: &rusqlite::Connection, game_id: i64) -> Result<bool> {
        Ok(tx.query_row(
            "SELECT COUNT(*) > 0 AND SUM(store != 'manual') = 0 FROM store_entries WHERE game_id = ?1",
            [game_id],
            |r| r.get(0),
        )?)
    }

    /// The user names a folder game (its folder had the wrong name). What was
    /// found by the old name is forgotten, so it's looked up again by the new
    /// one; art the user picked stays. Store games keep their store's name.
    pub fn rename_game(&mut self, game_id: i64, title: &str) -> Result<()> {
        let title = title.trim();
        if title.is_empty() {
            return Err(DbError::Invalid("A game needs a name".into()));
        }
        let tx = self.conn.transaction()?;
        if !Self::folder_only(&tx, game_id)? {
            return Err(DbError::Invalid("Only games from your game folders can be renamed".into()));
        }
        tx.execute(
            "UPDATE games SET title = ?2, norm_title = ?3,
                    details_json = NULL, details_checked_at = NULL, description = NULL,
                    wd_item = NULL, wd_checked_at = NULL, sgdb_checked_at = NULL,
                    save_paths_json = NULL, save_checked_at = NULL,
                    store_cover = NULL, store_hero = NULL,
                    cover = CASE WHEN art_source = 'user' THEN cover END,
                    hero = CASE WHEN art_source = 'user' THEN hero END,
                    logo = CASE WHEN art_source = 'user' THEN logo END,
                    art_source = CASE WHEN art_source = 'user' THEN 'user' END
              WHERE id = ?1",
            params![game_id, title, normalize_title(title)],
        )?;
        tx.execute("DELETE FROM game_links WHERE game_id = ?1 AND source = 'wikidata'", [game_id])?;
        tx.commit()?;
        Ok(())
    }

    /// Removes a hidden folder game and everything Hearth recorded for it,
    /// its hiding included: found again later (the folder put back), it
    /// starts over in the library, and the user can hide it again.
    pub fn remove_game(&mut self, game_id: i64) -> Result<()> {
        let tx = self.conn.transaction()?;
        if !Self::folder_only(&tx, game_id)? {
            return Err(DbError::Invalid("Only games from your game folders can be removed; hide store games".into()));
        }
        let hidden: bool = tx.query_row(
            "SELECT COUNT(*) > 0 AND SUM(h.store IS NULL) = 0 FROM store_entries e
               LEFT JOIN hidden h ON h.store = e.store AND h.store_game_id = e.store_game_id
              WHERE e.game_id = ?1",
            [game_id],
            |r| r.get(0),
        )?;
        if !hidden {
            return Err(DbError::Invalid("Hide the game first; only hidden games can be removed".into()));
        }
        tx.execute(
            "DELETE FROM hidden WHERE (store, store_game_id) IN
               (SELECT store, store_game_id FROM store_entries WHERE game_id = ?1)",
            [game_id],
        )?;
        tx.execute("DELETE FROM games WHERE id = ?1", [game_id])?;
        tx.commit()?;
        Ok(())
    }

    /// Replace the saved running sessions: (game id, started, last seen).
    pub fn checkpoint_active(&mut self, active: &[(i64, i64, i64)]) -> Result<()> {
        self.save_tracking(&[], &[], active)
    }

    /// What the tracker just ended (tracker sessions and idle time, each as
    /// game id, the store entry it ran from, start, end) and its running
    /// sessions, saved together: a crash can't leave an ended session in the
    /// checkpoint to be recovered twice. A game that's gone (combined into
    /// another a moment ago) is skipped, so it can't stop the rest saving.
    pub fn save_tracking(&mut self, ended: &[Span], idle: &[Span], active: &[(i64, i64, i64)]) -> Result<()> {
        let tx = self.conn.transaction()?;
        for (game, entry, started, until) in ended {
            tx.execute(
                "INSERT INTO sessions (game_id, entry_id, started_at, ended_at, source)
                 SELECT ?1, ?2, ?3, ?4, 'tracker' WHERE EXISTS (SELECT 1 FROM games WHERE id = ?1)",
                params![game, entry, started, until],
            )?;
        }
        for (game, entry, started, until) in idle {
            tx.execute(
                "INSERT INTO idle_time (game_id, entry_id, started_at, ended_at)
                 SELECT ?1, ?2, ?3, ?4 WHERE EXISTS (SELECT 1 FROM games WHERE id = ?1)",
                params![game, entry, started, until],
            )?;
        }
        tx.execute("DELETE FROM active_sessions", [])?;
        for (game, started, seen) in active {
            tx.execute(
                "INSERT OR REPLACE INTO active_sessions (game_id, started_at, last_seen)
                 SELECT ?1, ?2, ?3 WHERE EXISTS (SELECT 1 FROM games WHERE id = ?1)",
                params![game, started, seen],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    /// Sessions that were running when Hearth last stopped; reading removes them.
    pub fn take_active(&mut self) -> Result<Vec<(i64, i64, i64)>> {
        let tx = self.conn.transaction()?;
        let rows: Vec<(i64, i64, i64)> = {
            let mut stmt = tx.prepare("SELECT game_id, started_at, last_seen FROM active_sessions")?;
            let rows = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
            rows.collect::<rusqlite::Result<_>>()?
        };
        tx.execute("DELETE FROM active_sessions", [])?;
        tx.commit()?;
        Ok(rows)
    }

    /// Install folders of installed games from every store except `except`.
    pub fn store_install_dirs(&self, except: StoreId) -> Result<Vec<String>> {
        let mut stmt = self.conn.prepare(
            "SELECT install_dir FROM store_entries
             WHERE installed = 1 AND install_dir IS NOT NULL AND store != ?1",
        )?;
        let rows = stmt.query_map([except.as_str()], |r| r.get(0))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Every game's id, most recently played first (so their details come first).
    pub fn game_ids(&self) -> Result<Vec<i64>> {
        let mut stmt = self.conn.prepare(
            "SELECT g.id FROM games g
              ORDER BY (SELECT MAX(e.store_last_played) FROM store_entries e WHERE e.game_id = g.id) DESC NULLS LAST, g.id",
        )?;
        let rows = stmt.query_map([], |r| r.get(0))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Games with no cover yet, with one of their store entries.
    pub fn games_missing_cover(&self) -> Result<Vec<i64>> {
        let mut stmt = self.conn.prepare("SELECT id FROM games WHERE cover IS NULL")?;
        let rows = stmt.query_map([], |r| r.get(0))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Games whose artwork comes (or should come) from a Steam store page:
    /// (game id, Steam app id). Covers from other stores are left alone.
    pub fn steam_art_targets(&self) -> Result<Vec<(i64, i64)>> {
        let mut stmt = self.conn.prepare(
            "SELECT g.id, CAST(e.store_game_id AS INTEGER) FROM games g
               JOIN store_entries e ON e.game_id = g.id AND e.store = 'steam'
              WHERE (g.cover IS NULL OR g.cover LIKE '%steamstatic.com%')
                AND COALESCE(g.art_source, 'store') = 'store'
             UNION
             SELECT g.id, json_extract(g.details_json, '$.steam_app_id') FROM games g
              WHERE g.details_json IS NOT NULL
                AND g.id NOT IN (SELECT game_id FROM store_entries WHERE store = 'steam')
                AND (g.cover IS NULL OR g.cover LIKE '%steamstatic.com%')
                AND COALESCE(g.art_source, 'store') = 'store'",
        )?;
        let rows = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Games still on store artwork that SteamGridDB hasn't been asked about
    /// since `older_than`: (id, title, Steam app id if known). Installed and
    /// recently played games come first.
    pub fn sgdb_targets(&self, older_than: i64, limit: i64) -> Result<Vec<(i64, String, Option<i64>)>> {
        let mut stmt = self.conn.prepare(
            "SELECT g.id, g.title,
                    COALESCE((SELECT CAST(e.store_game_id AS INTEGER) FROM store_entries e
                               WHERE e.game_id = g.id AND e.store = 'steam' LIMIT 1),
                             json_extract(g.details_json, '$.steam_app_id'))
               FROM games g
              WHERE COALESCE(g.art_source, 'store') = 'store'
                AND (g.sgdb_checked_at IS NULL OR g.sgdb_checked_at < ?1)
              ORDER BY (SELECT MAX(installed) FROM store_entries e WHERE e.game_id = g.id) DESC,
                       (SELECT MAX(store_last_played) FROM store_entries e WHERE e.game_id = g.id) DESC
              LIMIT ?2",
        )?;
        let rows = stmt.query_map(params![older_than, limit], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn mark_sgdb_checked(&self, game_id: i64, now: i64) -> Result<()> {
        self.conn
            .execute("UPDATE games SET sgdb_checked_at = ?2 WHERE id = ?1", params![game_id, now])?;
        Ok(())
    }

    /// Set one piece of artwork. `kind` is "cover", "hero" or "logo";
    /// `source` is "store", "sgdb" or "user". Hand-picked art is never
    /// replaced by an automatic source.
    pub fn set_art(&self, game_id: i64, kind: &str, url: &str, source: &str) -> Result<bool> {
        let column = match kind {
            "cover" => "cover",
            "hero" => "hero",
            "logo" => "logo",
            _ => return Ok(false),
        };
        let sql = format!(
            "UPDATE games SET {column} = ?2, art_source = ?3
              WHERE id = ?1 AND (?3 = 'user' OR COALESCE(art_source, 'store') != 'user')"
        );
        Ok(self.conn.execute(&sql, params![game_id, url, source])? > 0)
    }

    pub fn set_status(&self, game_id: i64, status: Option<GameStatus>) -> Result<()> {
        self.conn.execute(
            "UPDATE games SET status = ?2 WHERE id = ?1",
            params![game_id, status.map(GameStatus::as_str)],
        )?;
        Ok(())
    }

    /// The user's collections with how many visible games each holds.
    pub fn collections(&self) -> Result<Vec<Collection>> {
        let mut stmt = self.conn.prepare(
            "SELECT c.id, c.name, COUNT(cg.game_id) FROM collections c
               LEFT JOIN collection_games cg ON cg.collection_id = c.id
              GROUP BY c.id ORDER BY c.name COLLATE NOCASE",
        )?;
        let rows = stmt.query_map([], |r| Ok(Collection { id: r.get(0)?, name: r.get(1)?, count: r.get(2)? }))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn create_collection(&self, name: &str) -> Result<i64> {
        self.conn.execute("INSERT INTO collections (name) VALUES (?1)", [name.trim()])?;
        Ok(self.conn.last_insert_rowid())
    }

    pub fn rename_collection(&self, id: i64, name: &str) -> Result<()> {
        self.conn.execute("UPDATE collections SET name = ?2 WHERE id = ?1", params![id, name.trim()])?;
        Ok(())
    }

    /// Deletes the list only; its games stay in the library.
    pub fn delete_collection(&self, id: i64) -> Result<()> {
        self.conn.execute("DELETE FROM collections WHERE id = ?1", [id])?;
        Ok(())
    }

    pub fn set_in_collection(&self, collection: i64, game: i64, member: bool) -> Result<()> {
        if member {
            self.conn.execute(
                "INSERT OR IGNORE INTO collection_games (collection_id, game_id) VALUES (?1, ?2)",
                params![collection, game],
            )?;
        } else {
            self.conn.execute(
                "DELETE FROM collection_games WHERE collection_id = ?1 AND game_id = ?2",
                params![collection, game],
            )?;
        }
        Ok(())
    }

    /// Games whose save locations haven't been looked up since `older_than`:
    /// (id, title, Steam app id if known).
    pub fn save_lookup_targets(&self, older_than: i64, limit: i64) -> Result<Vec<(i64, String, Option<i64>)>> {
        let mut stmt = self.conn.prepare(
            "SELECT g.id, g.title,
                    COALESCE((SELECT CAST(e.store_game_id AS INTEGER) FROM store_entries e
                               WHERE e.game_id = g.id AND e.store = 'steam' LIMIT 1),
                             json_extract(g.details_json, '$.steam_app_id'))
               FROM games g
              WHERE g.save_checked_at IS NULL OR g.save_checked_at < ?1
              LIMIT ?2",
        )?;
        let rows = stmt.query_map(params![older_than, limit], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn set_save_paths(&self, game_id: i64, paths: &[String], now: i64) -> Result<()> {
        let json = serde_json::to_string(paths).unwrap_or_else(|_| "[]".into());
        self.conn.execute(
            "UPDATE games SET save_paths_json = ?2, save_checked_at = ?3 WHERE id = ?1",
            params![game_id, json, now],
        )?;
        Ok(())
    }

    /// Games with known save locations: (id, paths, an install folder).
    pub fn save_locations(&self) -> Result<Vec<(i64, Vec<String>, Option<String>)>> {
        let mut stmt = self.conn.prepare(
            "SELECT g.id, g.save_paths_json,
                    (SELECT install_dir FROM store_entries e WHERE e.game_id = g.id AND e.install_dir IS NOT NULL LIMIT 1)
               FROM games g WHERE g.save_paths_json IS NOT NULL AND g.save_paths_json != '[]'",
        )?;
        let rows = stmt.query_map([], |r| {
            let json: String = r.get(1)?;
            Ok((r.get(0)?, serde_json::from_str(&json).unwrap_or_default(), r.get(2)?))
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// The play timer read from the game's saves. True when it changed.
    pub fn set_save_played(&self, game_id: i64, secs: i64) -> Result<bool> {
        Ok(self.conn.execute(
            "UPDATE games SET save_played_secs = ?2 WHERE id = ?1 AND save_played_secs IS NOT ?2",
            params![game_id, secs],
        )? > 0)
    }

    pub fn set_save_seen(&self, game_id: i64, at: i64) -> Result<bool> {
        Ok(self.conn.execute(
            "UPDATE games SET save_seen_at = ?2 WHERE id = ?1 AND (save_seen_at IS NULL OR save_seen_at != ?2)",
            params![game_id, at],
        )? > 0)
    }

    /// The store's own (cover, background), whatever is showing now.
    pub fn store_art(&self, game_id: i64) -> Result<(Option<String>, Option<String>)> {
        Ok(self
            .conn
            .query_row("SELECT store_cover, store_hero FROM games WHERE id = ?1", [game_id], |r| Ok((r.get(0)?, r.get(1)?)))
            .optional()?
            .unwrap_or((None, None)))
    }

    /// Games Wikidata hasn't been asked about since `older_than`: (id, title,
    /// Steam app id if known). Installed and recently played games first.
    pub fn wikidata_targets(&self, older_than: i64, limit: i64) -> Result<Vec<(i64, String, Option<i64>)>> {
        let mut stmt = self.conn.prepare(
            "SELECT g.id, g.title,
                    COALESCE((SELECT CAST(e.store_game_id AS INTEGER) FROM store_entries e
                               WHERE e.game_id = g.id AND e.store = 'steam' LIMIT 1),
                             json_extract(g.details_json, '$.steam_app_id'))
               FROM games g
              WHERE g.wd_checked_at IS NULL OR g.wd_checked_at < ?1
              ORDER BY (SELECT MAX(installed) FROM store_entries e WHERE e.game_id = g.id) DESC,
                       (SELECT MAX(store_last_played) FROM store_entries e WHERE e.game_id = g.id) DESC
              LIMIT ?2",
        )?;
        let rows = stmt.query_map(params![older_than, limit], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// What Wikidata says about a game: its item (None when nothing matched)
    /// and its (role, entity id, label) links. Replaces what Wikidata said
    /// before; the user's own additions and removals stay.
    pub fn set_wikidata(&self, game_id: i64, item: Option<&str>, links: &[(&str, &str, &str)], now: i64) -> Result<()> {
        let tx = self.conn.unchecked_transaction()?;
        tx.execute("DELETE FROM game_links WHERE game_id = ?1 AND source = 'wikidata'", [game_id])?;
        for (role, id, label) in links {
            tx.execute(
                "INSERT INTO entities (id, label) VALUES (?1, ?2) ON CONFLICT (id) DO UPDATE SET label = excluded.label",
                params![id, label],
            )?;
            // A link the user added or took away already has a row: theirs wins.
            tx.execute(
                "INSERT OR IGNORE INTO game_links (game_id, role, entity, source) VALUES (?1, ?2, ?3, 'wikidata')",
                params![game_id, role, id],
            )?;
        }
        tx.execute("UPDATE games SET wd_item = ?2, wd_checked_at = ?3 WHERE id = ?1", params![game_id, item, now])?;
        tx.commit()?;
        Ok(())
    }

    /// Wikidata entities whose parents haven't been looked up since `older_than`.
    pub fn entities_without_parents(&self, older_than: i64, limit: i64) -> Result<Vec<String>> {
        let mut stmt = self.conn.prepare(
            "SELECT id FROM entities
              WHERE id NOT LIKE 'user:%' AND (parents_checked_at IS NULL OR parents_checked_at < ?1)
              LIMIT ?2",
        )?;
        let rows = stmt.query_map(params![older_than, limit], |r| r.get(0))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// The parents found for each of `checked`, as (child, parent, parent label).
    /// Replaces what Wikidata said before about those; the user's changes stay.
    pub fn set_parents(&self, checked: &[String], parents: &[(&str, &str, &str)], now: i64) -> Result<()> {
        let tx = self.conn.unchecked_transaction()?;
        for child in checked {
            tx.execute("DELETE FROM entity_parents WHERE child = ?1 AND source = 'wikidata'", [child])?;
            tx.execute("UPDATE entities SET parents_checked_at = ?2 WHERE id = ?1", params![child, now])?;
        }
        for (child, parent, label) in parents {
            tx.execute(
                "INSERT INTO entities (id, label) VALUES (?1, ?2) ON CONFLICT (id) DO UPDATE SET label = excluded.label",
                params![parent, label],
            )?;
            tx.execute(
                "INSERT OR IGNORE INTO entity_parents (child, parent, source) VALUES (?1, ?2, 'wikidata')",
                params![child, parent],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    /// Every series, company, "part of" step and game link, minus what the
    /// user took away.
    pub fn smart_index(&self) -> Result<SmartIndex> {
        let mut stmt = self.conn.prepare("SELECT id, label FROM entities")?;
        let entities = stmt
            .query_map([], |r| Ok(Entity { id: r.get(0)?, label: r.get(1)? }))?
            .collect::<rusqlite::Result<_>>()?;
        let mut stmt = self.conn.prepare("SELECT child, parent FROM entity_parents WHERE source != 'removed'")?;
        let parents = stmt
            .query_map([], |r| Ok(EntityParent { child: r.get(0)?, parent: r.get(1)? }))?
            .collect::<rusqlite::Result<_>>()?;
        let mut stmt = self.conn.prepare(
            "SELECT l.game_id, l.role, l.entity, l.source = 'user' FROM game_links l
               JOIN games g ON g.id = l.game_id
              WHERE l.source != 'removed'",
        )?;
        let links = stmt
            .query_map([], |r| Ok(GameLink { game_id: r.get(0)?, role: r.get(1)?, entity: r.get(2)?, by_user: r.get(3)? }))?
            .collect::<rusqlite::Result<_>>()?;
        Ok(SmartIndex { entities, parents, links })
    }

    /// The user puts a game in a series (or credits a company), or takes it
    /// out. Taking out a Wikidata link remembers that, so a refresh can't
    /// bring it back.
    pub fn set_game_link(&self, game_id: i64, role: &str, entity: &str, on: bool) -> Result<()> {
        if on {
            self.conn.execute(
                "INSERT INTO game_links (game_id, role, entity, source) VALUES (?1, ?2, ?3, 'user')
                 ON CONFLICT (game_id, role, entity) DO UPDATE SET source = 'user'",
                params![game_id, role, entity],
            )?;
        } else {
            // A franchise shows as a series, so taking a series away takes
            // the franchise link too. The marker stays even where Wikidata
            // hasn't said it yet, so no later refresh can add it.
            let roles: &[&str] = if role == "series" { &["series", "franchise"] } else { &[role] };
            for r in roles {
                self.conn.execute(
                    "INSERT INTO game_links (game_id, role, entity, source) VALUES (?1, ?2, ?3, 'removed')
                     ON CONFLICT (game_id, role, entity) DO UPDATE SET source = 'removed'",
                    params![game_id, r, entity],
                )?;
            }
        }
        Ok(())
    }

    /// The user says `child` is part of `parent` (EA Romania of Electronic
    /// Arts, where Wikidata names no owner), or that it isn't. Either way it
    /// stays so through every refresh.
    pub fn set_entity_parent(&self, child: &str, parent: &str, on: bool) -> Result<()> {
        self.conn.execute(
            "INSERT INTO entity_parents (child, parent, source) VALUES (?1, ?2, ?3)
             ON CONFLICT (child, parent) DO UPDATE SET source = excluded.source",
            params![child, parent, if on { "user" } else { "removed" }],
        )?;
        Ok(())
    }

    /// A series of the user's own (Wikidata has none for these games). Returns its id.
    pub fn create_entity(&self, label: &str) -> Result<String> {
        let id: String = self.conn.query_row("SELECT 'user:' || lower(hex(randomblob(6)))", [], |r| r.get(0))?;
        self.conn.execute("INSERT INTO entities (id, label) VALUES (?1, ?2)", params![id, label.trim()])?;
        Ok(id)
    }

    /// Back to the store's artwork at once; SteamGridDB's picks apply again
    /// on the next art refresh.
    pub fn reset_art(&self, game_id: i64) -> Result<()> {
        self.conn.execute(
            "UPDATE games SET cover = store_cover, hero = store_hero, logo = NULL, art_source = NULL,
                    sgdb_checked_at = NULL
              WHERE id = ?1",
            [game_id],
        )?;
        Ok(())
    }

    /// Forget lookups that found nothing, so they're tried again (after the
    /// matcher improves, or at startup).
    pub fn clear_detail_misses(&self) -> Result<()> {
        self.conn.execute(
            "UPDATE games SET details_checked_at = NULL WHERE details_json IS NULL",
            [],
        )?;
        Ok(())
    }

    /// Replace a game's artwork (the user picked its store page).
    /// Returns whether anything actually changed.
    pub fn set_game_art(&self, game_id: i64, cover: &str, hero: &str, logo: &str) -> Result<bool> {
        let n = self.conn.execute(
            "UPDATE games SET cover = ?2, hero = ?3, logo = ?4, store_cover = ?2, store_hero = ?3
             WHERE id = ?1 AND (cover IS NOT ?2 OR hero IS NOT ?3 OR logo IS NOT ?4
                                OR store_cover IS NOT ?2 OR store_hero IS NOT ?3)",
            params![game_id, cover, hero, logo],
        )?;
        Ok(n > 0)
    }

    /// Rewrites saved art addresses that need changing. `fix(url, slot)`
    /// (slot is "cover", "hero" or "logo") returns the new address, or None
    /// to keep it. Returns how many games changed.
    pub fn rewrite_art(&self, fix: impl Fn(&str, &str) -> Option<String>) -> Result<usize> {
        let mut changes = Vec::new();
        {
            let mut stmt = self.conn.prepare("SELECT id, cover, hero, logo FROM games")?;
            let rows = stmt.query_map([], |r| {
                Ok((r.get::<_, i64>(0)?, r.get::<_, Option<String>>(1)?, r.get::<_, Option<String>>(2)?, r.get::<_, Option<String>>(3)?))
            })?;
            for row in rows {
                let (id, cover, hero, logo) = row?;
                let new = |url: &Option<String>, slot| url.as_deref().and_then(|u| fix(u, slot));
                let (c, h, l) = (new(&cover, "cover"), new(&hero, "hero"), new(&logo, "logo"));
                if c.is_some() || h.is_some() || l.is_some() {
                    changes.push((id, c.or(cover), h.or(hero), l.or(logo)));
                }
            }
        }
        for (id, cover, hero, logo) in &changes {
            self.conn.execute("UPDATE games SET cover = ?2, hero = ?3, logo = ?4 WHERE id = ?1", params![id, cover, hero, logo])?;
        }
        Ok(changes.len())
    }

    /// A store's description for the game behind one of its entries, if the
    /// game has none yet.
    pub fn set_description_if_missing(&self, store: StoreId, store_game_id: &str, description: &str) -> Result<()> {
        self.conn.execute(
            "UPDATE games SET description = ?3
             WHERE description IS NULL
               AND id = (SELECT game_id FROM store_entries WHERE store = ?1 AND store_game_id = ?2)",
            params![store.as_str(), store_game_id, description],
        )?;
        Ok(())
    }

    /// Re-checks saved descriptions: `fix(title, description)` returns the
    /// text to keep, or None to clear it. Returns how many changed.
    pub fn rewrite_descriptions(&self, fix: impl Fn(&str, &str) -> Option<String>) -> Result<usize> {
        let rows: Vec<(i64, String, String)> = {
            let mut stmt = self.conn.prepare("SELECT id, title, description FROM games WHERE description IS NOT NULL")?;
            let rows = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
            rows.collect::<rusqlite::Result<_>>()?
        };
        let mut changed = 0;
        for (id, title, old) in rows {
            let new = fix(&title, &old);
            if new.as_deref() != Some(old.as_str()) {
                self.conn.execute("UPDATE games SET description = ?2 WHERE id = ?1", params![id, new])?;
                changed += 1;
            }
        }
        Ok(changed)
    }

    /// A description found for a game directly (GOG's catalogue, by title).
    pub fn set_game_description(&self, game_id: i64, description: &str) -> Result<()> {
        self.conn.execute("UPDATE games SET description = ?2 WHERE id = ?1", params![game_id, description])?;
        Ok(())
    }

    /// Set artwork on a game directly (from matched store-page details).
    pub fn set_game_art_if_missing(&self, game_id: i64, cover: &str, hero: &str, logo: &str) -> Result<()> {
        self.conn.execute(
            "UPDATE games SET cover = COALESCE(cover, ?2), hero = COALESCE(hero, ?3), logo = COALESCE(logo, ?4),
                    store_cover = COALESCE(store_cover, ?2), store_hero = COALESCE(store_hero, ?3)
             WHERE id = ?1",
            params![game_id, cover, hero, logo],
        )?;
        Ok(())
    }

    /// Cached store-page details: `(json, checked_at)`. `json` is `None` when
    /// a lookup found nothing, so it isn't retried on every click.
    pub fn details(&self, game_id: i64) -> Result<Option<(Option<String>, i64)>> {
        Ok(self
            .conn
            .query_row(
                "SELECT details_json, details_checked_at FROM games WHERE id = ?1 AND details_checked_at IS NOT NULL",
                [game_id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?)
    }

    pub fn set_details(&self, game_id: i64, json: Option<&str>, now: i64) -> Result<()> {
        self.conn.execute(
            "UPDATE games SET details_json = ?2, details_checked_at = ?3 WHERE id = ?1",
            params![game_id, json, now],
        )?;
        Ok(())
    }

    pub fn install_size(&self, game_id: i64) -> Result<Option<i64>> {
        Ok(self
            .conn
            .query_row("SELECT install_size FROM games WHERE id = ?1", [game_id], |r| r.get(0))
            .optional()?
            .flatten())
    }

    pub fn set_install_size(&self, game_id: i64, bytes: i64) -> Result<()> {
        self.conn
            .execute("UPDATE games SET install_size = ?2 WHERE id = ?1", params![game_id, bytes])?;
        Ok(())
    }

    /// Drop store entries that turned out not to be games, and any game left with no entries.
    pub fn remove_entries(&mut self, store: StoreId, store_game_ids: &[&str]) -> Result<()> {
        let tx = self.conn.transaction()?;
        for id in store_game_ids {
            tx.execute(
                "DELETE FROM store_entries WHERE store = ?1 AND store_game_id = ?2",
                params![store.as_str(), id],
            )?;
        }
        tx.execute(
            "DELETE FROM games WHERE id NOT IN (SELECT game_id FROM store_entries)",
            [],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// Fill artwork the store supplies, without overwriting anything already chosen.
    pub fn set_art_if_missing(
        &self,
        store: StoreId,
        store_game_id: &str,
        cover: Option<&str>,
        hero: Option<&str>,
        logo: Option<&str>,
    ) -> Result<()> {
        self.conn.execute(
            "UPDATE games SET cover = COALESCE(cover, ?3), hero = COALESCE(hero, ?4),
                logo = COALESCE(logo, ?5),
                store_cover = COALESCE(store_cover, ?3), store_hero = COALESCE(store_hero, ?4)
             WHERE id = (SELECT game_id FROM store_entries WHERE store = ?1 AND store_game_id = ?2)",
            params![store.as_str(), store_game_id, cover, hero, logo],
        )?;
        Ok(())
    }

    /// Adds a way to play (id None) or updates one; returns its id.
    pub fn save_launch_option(
        &self,
        id: Option<i64>,
        game_id: i64,
        name: &str,
        path: &str,
        args: &str,
        working_dir: Option<&str>,
    ) -> Result<i64> {
        let working_dir = working_dir.map(str::trim).filter(|d| !d.is_empty());
        match id {
            Some(id) => {
                self.conn.execute(
                    "UPDATE launch_options SET name = ?2, path = ?3, args = ?4, working_dir = ?5 WHERE id = ?1",
                    params![id, name.trim(), path.trim(), args.trim(), working_dir],
                )?;
                Ok(id)
            }
            None => {
                self.conn.execute(
                    "INSERT INTO launch_options (game_id, name, path, args, working_dir) VALUES (?1, ?2, ?3, ?4, ?5)",
                    params![game_id, name.trim(), path.trim(), args.trim(), working_dir],
                )?;
                Ok(self.conn.last_insert_rowid())
            }
        }
    }

    pub fn delete_launch_option(&self, id: i64) -> Result<()> {
        self.conn.execute("DELETE FROM launch_options WHERE id = ?1", [id])?;
        Ok(())
    }

    /// What Play does for a game: one of its ways to play, or None for the store.
    pub fn set_default_launch(&self, game_id: i64, option: Option<i64>) -> Result<()> {
        self.conn.execute(
            "UPDATE launch_options SET is_default = (id IS ?2) WHERE game_id = ?1",
            params![game_id, option],
        )?;
        Ok(())
    }

    /// The program a folder game's Play starts, relative to its install
    /// folder; None goes back to the one the folder scan chose.
    pub fn set_launch_exe(&self, entry_id: i64, exe: Option<&str>) -> Result<()> {
        self.conn.execute(
            "UPDATE store_entries SET launch_exe = ?2 WHERE id = ?1 AND store = ?3",
            params![entry_id, exe, StoreId::Manual.as_str()],
        )?;
        Ok(())
    }

    pub fn launch_option(&self, id: i64) -> Result<Option<LaunchOption>> {
        Ok(self
            .conn
            .query_row(
                "SELECT id, game_id, name, path, args, working_dir, is_default FROM launch_options WHERE id = ?1",
                [id],
                launch_option_row,
            )
            .optional()?)
    }

    /// Makes `other` a version of `keep` (GTA V Enhanced into GTA V): one
    /// library entry from then on, which syncs never split again. Everything
    /// attached to `other` moves over: store entries, sessions (remembering
    /// which version each came from, so separating gives them back),
    /// collections, series and studios, ways to play, favourite and status.
    pub fn combine_games(&mut self, keep: i64, other: i64) -> Result<()> {
        if keep == other {
            return Ok(());
        }
        let tx = self.conn.transaction()?;
        // Sessions and idle time so far belong to the version that was there:
        // the game's first entry.
        for g in [keep, other] {
            for table in ["sessions", "idle_time"] {
                tx.execute(
                    &format!(
                        "UPDATE {table} SET entry_id = (SELECT MIN(id) FROM store_entries WHERE game_id = ?1)
                         WHERE game_id = ?1 AND entry_id IS NULL"
                    ),
                    [g],
                )?;
            }
        }
        tx.execute("UPDATE store_entries SET game_id = ?1 WHERE game_id = ?2", [keep, other])?;
        tx.execute("UPDATE sessions SET game_id = ?1 WHERE game_id = ?2", [keep, other])?;
        tx.execute("UPDATE idle_time SET game_id = ?1 WHERE game_id = ?2", [keep, other])?;
        tx.execute(
            "INSERT OR IGNORE INTO collection_games (collection_id, game_id)
             SELECT collection_id, ?1 FROM collection_games WHERE game_id = ?2",
            [keep, other],
        )?;
        tx.execute(
            "INSERT OR IGNORE INTO game_links (game_id, role, entity, source)
             SELECT ?1, role, entity, source FROM game_links WHERE game_id = ?2",
            [keep, other],
        )?;
        // One default way to play: the kept game's, if it has one.
        tx.execute(
            "UPDATE launch_options SET game_id = ?1,
                is_default = is_default AND NOT EXISTS
                    (SELECT 1 FROM launch_options WHERE game_id = ?1 AND is_default)
             WHERE game_id = ?2",
            [keep, other],
        )?;
        tx.execute("UPDATE OR IGNORE active_sessions SET game_id = ?1 WHERE game_id = ?2", [keep, other])?;
        tx.execute(
            "UPDATE games SET
                favorite = MAX(favorite, (SELECT favorite FROM games WHERE id = ?2)),
                status = COALESCE(status, (SELECT status FROM games WHERE id = ?2)),
                save_paths_json = COALESCE(save_paths_json, (SELECT save_paths_json FROM games WHERE id = ?2)),
                save_played_secs = COALESCE(save_played_secs, (SELECT save_played_secs FROM games WHERE id = ?2)),
                save_seen_at = NULLIF(MAX(COALESCE(save_seen_at, 0), COALESCE((SELECT save_seen_at FROM games WHERE id = ?2), 0)), 0),
                added_at = MIN(added_at, (SELECT added_at FROM games WHERE id = ?2)),
                install_size = NULL
             WHERE id = ?1",
            [keep, other],
        )?;
        tx.execute("UPDATE title_aliases SET game_id = ?1 WHERE game_id = ?2", [keep, other])?;
        tx.execute(
            "INSERT OR REPLACE INTO title_aliases (norm_title, game_id)
             SELECT norm_title, ?1 FROM games WHERE id = ?2",
            [keep, other],
        )?;
        tx.execute("DELETE FROM games WHERE id = ?1", [other])?;
        tx.commit()?;
        Ok(())
    }

    /// Takes one version back out of a combined game into a game of its own,
    /// under its store title, with the sessions recorded for it. Every entry
    /// with that title goes (the same version on Steam and Epic). Returns
    /// the new game's id.
    pub fn separate_version(&mut self, game_id: i64, entry_id: i64) -> Result<i64> {
        let tx = self.conn.transaction()?;
        let (title, game_title, norm): (Option<String>, String, String) = tx.query_row(
            "SELECT e.title, g.title, g.norm_title FROM store_entries e JOIN games g ON g.id = e.game_id
             WHERE e.id = ?1 AND e.game_id = ?2",
            [entry_id, game_id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )?;
        let title = title.unwrap_or(game_title);
        // The entries the panel shows as this version (see versions.ts).
        let key = version_key(&title);
        let moving: Vec<i64> = {
            let mut stmt = tx.prepare(
                "SELECT e.id, COALESCE(e.title, g.title) FROM store_entries e JOIN games g ON g.id = e.game_id
                 WHERE e.game_id = ?1",
            )?;
            let rows = stmt.query_map([game_id], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)))?;
            let mut ids = Vec::new();
            for row in rows {
                let (id, t) = row?;
                if id == entry_id || version_key(&t) == key {
                    ids.push(id);
                }
            }
            ids
        };
        let total: i64 = tx.query_row("SELECT COUNT(*) FROM store_entries WHERE game_id = ?1", [game_id], |r| r.get(0))?;
        if moving.len() as i64 >= total {
            return Err(DbError::Invalid("That's the game's only version".into()));
        }
        let new_norm = normalize_title(&title);
        tx.execute(
            "INSERT INTO games (title, norm_title, added_at) SELECT ?1, ?2, added_at FROM games WHERE id = ?3",
            params![title, new_norm, game_id],
        )?;
        let new_id = tx.last_insert_rowid();
        for id in &moving {
            tx.execute("UPDATE store_entries SET game_id = ?1 WHERE id = ?2", [new_id, *id])?;
            tx.execute("UPDATE sessions SET game_id = ?1 WHERE entry_id = ?2 AND game_id = ?3", [new_id, *id, game_id])?;
            tx.execute("UPDATE idle_time SET game_id = ?1 WHERE entry_id = ?2 AND game_id = ?3", [new_id, *id, game_id])?;
        }
        tx.execute("DELETE FROM title_aliases WHERE norm_title = ?1", [&new_norm])?;
        // Taking out the version the game was named after: it takes the
        // name with it, and the game is named after a version that stays.
        if new_norm == norm {
            let rest: String = tx.query_row(
                "SELECT COALESCE(title, ?2) FROM store_entries WHERE game_id = ?1 ORDER BY id LIMIT 1",
                params![game_id, title],
                |r| r.get(0),
            )?;
            let rest_norm = normalize_title(&rest);
            tx.execute("DELETE FROM title_aliases WHERE norm_title = ?1", [&rest_norm])?;
            tx.execute(
                "UPDATE games SET title = ?2, norm_title = ?3 WHERE id = ?1",
                params![game_id, rest, rest_norm],
            )?;
        }
        tx.execute("UPDATE games SET install_size = NULL WHERE id = ?1", [game_id])?;
        tx.commit()?;
        Ok(new_id)
    }

    pub fn set_favorite(&self, game_id: i64, favorite: bool) -> Result<()> {
        self.conn.execute(
            "UPDATE games SET favorite = ?2 WHERE id = ?1",
            params![game_id, favorite],
        )?;
        Ok(())
    }

    pub fn record_session(
        &self,
        game_id: i64,
        started_at: i64,
        ended_at: i64,
        source: SessionSource,
    ) -> Result<i64> {
        let source = match source {
            SessionSource::Hub => "hub",
            SessionSource::Tracker => "tracker",
        };
        self.conn.execute(
            "INSERT INTO sessions (game_id, started_at, ended_at, source) VALUES (?1, ?2, ?3, ?4)",
            params![game_id, started_at, ended_at, source],
        )?;
        Ok(self.conn.last_insert_rowid())
    }

    /// Time a game ran while its player was idle: part of the time it was
    /// open, not of the time played.
    pub fn record_idle(&self, game_id: i64, started_at: i64, ended_at: i64) -> Result<()> {
        self.conn.execute(
            "INSERT INTO idle_time (game_id, started_at, ended_at) VALUES (?1, ?2, ?3)",
            params![game_id, started_at, ended_at],
        )?;
        Ok(())
    }

    /// One game's own choice about idle time; None follows the setting.
    pub fn set_idle_mode(&self, game_id: i64, mode: Option<IdleMode>) -> Result<()> {
        self.conn.execute("UPDATE games SET idle_mode = ?2 WHERE id = ?1", params![game_id, mode.map(IdleMode::as_str)])?;
        Ok(())
    }

    /// Games with their own choice about idle time.
    pub fn idle_modes(&self) -> Result<Vec<(i64, IdleMode)>> {
        let mut stmt = self.conn.prepare("SELECT id, idle_mode FROM games WHERE idle_mode IS NOT NULL")?;
        let rows = stmt.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)))?;
        let mut out = Vec::new();
        for row in rows {
            let (id, mode) = row?;
            out.extend(IdleMode::parse(&mode).map(|m| (id, m)));
        }
        Ok(out)
    }

    /// Forget one recorded session (a game left running overnight); the
    /// game's playtime and last played follow, as both come from sessions.
    /// The idle time right after it (the away pause that ended it) goes too:
    /// a game left running overnight is mostly idle time.
    pub fn delete_session(&self, id: i64) -> Result<()> {
        self.in_transaction(|db| {
            db.conn.execute(
                "DELETE FROM idle_time WHERE EXISTS
                    (SELECT 1 FROM sessions s WHERE s.id = ?1 AND s.game_id = idle_time.game_id AND s.ended_at = idle_time.started_at)",
                [id],
            )?;
            db.conn.execute("DELETE FROM sessions WHERE id = ?1", [id])?;
            Ok(())
        })
    }

    /// Every recorded play session of games that aren't hidden, oldest first
    /// (the Stats page's history).
    pub fn sessions(&self) -> Result<Vec<PlaySession>> {
        let mut stmt = self.conn.prepare(
            "SELECT s.id, s.game_id, s.started_at, s.ended_at, s.source FROM sessions s
             WHERE EXISTS (
                 SELECT 1 FROM store_entries e
                 WHERE e.game_id = s.game_id
                   AND NOT EXISTS (SELECT 1 FROM hidden h WHERE h.store = e.store AND h.store_game_id = e.store_game_id))
             ORDER BY s.started_at",
        )?;
        let rows = stmt.query_map([], |r| {
            let source: String = r.get(4)?;
            Ok(PlaySession {
                id: r.get(0)?,
                game_id: r.get(1)?,
                started_at: r.get(2)?,
                ended_at: r.get(3)?,
                source: if source == "hub" { SessionSource::Hub } else { SessionSource::Tracker },
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Install folders of installed games, for the tracker to match processes
    /// against: (game id, store entry id, folder).
    pub fn install_dirs(&self) -> Result<Vec<(i64, Option<i64>, String)>> {
        let mut stmt = self.conn.prepare(
            "SELECT game_id, id, install_dir FROM store_entries
             WHERE installed = 1 AND install_dir IS NOT NULL",
        )?;
        let rows = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn game(&self, game_id: i64) -> Result<Option<Game>> {
        Ok(self.load_games(Some(game_id))?.into_iter().next())
    }

    /// (visible, hidden) game counts, from one read of the library.
    pub fn game_counts(&self) -> Result<(usize, usize)> {
        let games = self.load_games(None)?;
        let hidden = games.iter().filter(|g| g.hidden).count();
        Ok((games.len() - hidden, hidden))
    }

    /// Runs `f` as one transaction: many small writes, one disk flush.
    /// Rolled back if `f` fails.
    pub fn in_transaction<T>(&self, f: impl FnOnce(&Self) -> Result<T>) -> Result<T> {
        let tx = self.conn.unchecked_transaction()?;
        let out = f(self)?;
        tx.commit()?;
        Ok(out)
    }

    pub fn list_games(&self, q: &LibraryQuery) -> Result<Vec<Game>> {
        let search = q
            .search
            .as_deref()
            .map(normalize_title)
            .filter(|s| !s.is_empty());
        let mut games: Vec<Game> = self
            .load_games(None)?
            .into_iter()
            .filter(|g| g.hidden == q.hidden_only)
            .filter(|g| match q.install {
                InstallFilter::All => true,
                InstallFilter::Installed => g.installed,
                InstallFilter::NotInstalled => !g.installed,
            })
            .filter(|g| q.stores.is_empty() || g.entries.iter().any(|e| q.stores.contains(&e.store)))
            .filter(|g| q.status.is_none_or(|s| g.status == Some(s)))
            .filter(|g| q.collection.is_none_or(|c| g.collections.contains(&c)))
            .filter(|g| {
                search
                    .as_ref()
                    .is_none_or(|s| normalize_title(&g.title).contains(s.as_str()))
            })
            .collect();
        games.sort_by_cached_key(|g| g.title.to_lowercase());
        Ok(games)
    }

    fn load_games(&self, only: Option<i64>) -> Result<Vec<Game>> {
        let mut entries: HashMap<i64, Vec<(StoreEntry, Option<i64>)>> = HashMap::new();
        {
            let mut stmt = self.conn.prepare(
                "SELECT e.id, e.game_id, e.store, e.store_game_id, e.installed, e.install_dir,
                        h.store IS NOT NULL, e.store_playtime_secs, e.store_baseline_secs,
                        e.store_last_played, e.launch_exe, e.title
                 FROM store_entries e
                 LEFT JOIN hidden h ON h.store = e.store AND h.store_game_id = e.store_game_id
                 WHERE ?1 IS NULL OR e.game_id = ?1
                 ORDER BY e.id",
            )?;
            let mut rows = stmt.query([only])?;
            while let Some(r) = rows.next()? {
                let store: String = r.get(2)?;
                let entry = StoreEntry {
                    id: r.get(0)?,
                    game_id: r.get(1)?,
                    store: StoreId::parse(&store).ok_or(DbError::BadStore(store))?,
                    store_game_id: r.get(3)?,
                    installed: r.get(4)?,
                    install_dir: r.get(5)?,
                    hidden: r.get(6)?,
                    store_playtime_secs: r.get(7)?,
                    store_baseline_secs: r.get(8)?,
                    launch_exe: r.get(10)?,
                    offline: false,
                    title: r.get(11)?,
                    last_played: r.get(9)?,
                };
                entries.entry(entry.game_id).or_default().push((entry, r.get(9)?));
            }
        }

        let mut sessions: HashMap<i64, (i64, i64)> = HashMap::new();
        {
            let mut stmt = self.conn.prepare(
                "SELECT game_id, SUM(ended_at - started_at), MAX(ended_at) FROM sessions
                 WHERE ?1 IS NULL OR game_id = ?1 GROUP BY game_id",
            )?;
            let rows = stmt.query_map([only], |r| Ok((r.get(0)?, (r.get(1)?, r.get(2)?))))?;
            for row in rows {
                let (id, v) = row?;
                sessions.insert(id, v);
            }
        }

        let mut idle: HashMap<i64, i64> = HashMap::new();
        {
            let mut stmt = self.conn.prepare(
                "SELECT game_id, SUM(ended_at - started_at) FROM idle_time
                 WHERE ?1 IS NULL OR game_id = ?1 GROUP BY game_id",
            )?;
            for row in stmt.query_map([only], |r| Ok((r.get(0)?, r.get(1)?)))? {
                let (id, secs) = row?;
                idle.insert(id, secs);
            }
        }

        let mut in_collections: HashMap<i64, Vec<i64>> = HashMap::new();
        {
            let mut stmt = self.conn.prepare(
                "SELECT game_id, collection_id FROM collection_games WHERE ?1 IS NULL OR game_id = ?1 ORDER BY collection_id",
            )?;
            let rows = stmt.query_map([only], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?)))?;
            for row in rows {
                let (g, c) = row?;
                in_collections.entry(g).or_default().push(c);
            }
        }

        let mut ways: HashMap<i64, Vec<LaunchOption>> = HashMap::new();
        {
            let mut stmt = self.conn.prepare(
                "SELECT id, game_id, name, path, args, working_dir, is_default FROM launch_options
                 WHERE ?1 IS NULL OR game_id = ?1 ORDER BY id",
            )?;
            for row in stmt.query_map([only], launch_option_row)? {
                let o = row?;
                ways.entry(o.game_id).or_default().push(o);
            }
        }

        let mut stmt = self.conn.prepare(
            "SELECT id, title, favorite, added_at, cover, hero, logo, description, save_seen_at, status, save_played_secs, idle_mode FROM games
             WHERE ?1 IS NULL OR id = ?1",
        )?;
        let rows = stmt.query_map([only], |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, bool>(2)?,
                r.get::<_, i64>(3)?,
                r.get::<_, Option<String>>(4)?,
                r.get::<_, Option<String>>(5)?,
                r.get::<_, Option<String>>(6)?,
                r.get::<_, Option<String>>(7)?,
                r.get::<_, Option<i64>>(8)?,
                r.get::<_, Option<String>>(9)?,
                r.get::<_, Option<i64>>(10)?,
                r.get::<_, Option<String>>(11)?,
            ))
        })?;

        let mut drives = Drives::default();
        let mut games = Vec::new();
        for row in rows {
            let (id, title, favorite, added_at, cover, hero, logo, description, save_seen, status, save_played, idle_mode) = row?;
            let idle_secs = idle.get(&id).copied().unwrap_or(0);
            let with_last = entries.remove(&id).unwrap_or_default();
            let (played_secs, hub_last) = sessions.get(&id).copied().unwrap_or((0, 0));
            // Idle time is time the game was open, as a store counts it.
            let hub_secs = played_secs + idle_secs;

            let store_total = with_last
                .iter()
                .filter_map(|(e, _)| e.store_playtime_secs)
                .reduce(|a, b| a + b);
            let baseline = with_last
                .iter()
                .filter_map(|(e, _)| e.store_baseline_secs)
                .reduce(|a, b| a + b);
            let last_played = with_last
                .iter()
                .filter_map(|(_, l)| *l)
                .chain((hub_last > 0).then_some(hub_last))
                // The newest save file dates sessions nobody else saw.
                .chain(save_seen)
                .max();
            let entries: Vec<StoreEntry> = with_last
                .into_iter()
                .map(|(mut e, _)| {
                    e.offline = e.install_dir.as_deref().is_some_and(|d| !drives.present(d));
                    e
                })
                .collect();
            let installed = entries.iter().any(|e| e.installed && !e.offline);
            let offline_drive = if installed {
                None
            } else {
                entries.iter().find(|e| e.offline).and_then(|e| e.install_dir.as_deref()).map(drive_label)
            };

            games.push(Game {
                id,
                title,
                favorite,
                hidden: !entries.is_empty() && entries.iter().all(|e| e.hidden),
                installed,
                added_at,
                last_played,
                // A store that times the game knows best; otherwise the game's
                // own timer from its saves, when it says more than Hearth timed.
                playtime_secs: match (store_total, save_played) {
                    (None, Some(s)) => s.max(merged_secs(None, baseline, hub_secs)),
                    _ => merged_secs(store_total, baseline, hub_secs),
                },
                cover,
                hero,
                logo,
                description,
                entries,
                status: status.as_deref().and_then(GameStatus::parse),
                collections: in_collections.remove(&id).unwrap_or_default(),
                offline_drive,
                launch_options: ways.remove(&id).unwrap_or_default(),
                idle_secs,
                idle_mode: idle_mode.as_deref().and_then(IdleMode::parse),
            });
        }
        Ok(games)
    }
}

fn launch_option_row(r: &rusqlite::Row) -> rusqlite::Result<LaunchOption> {
    let path: String = r.get(3)?;
    Ok(LaunchOption {
        id: r.get(0)?,
        game_id: r.get(1)?,
        name: r.get(2)?,
        missing: way_missing(&path),
        path,
        args: r.get(4)?,
        working_dir: r.get(5)?,
        is_default: r.get(6)?,
    })
}

/// A way's program is gone: a full path that isn't on disk. A bare name is
/// looked up on PATH when it runs, so it's never counted as gone, and neither
/// is one on a drive that isn't connected (the game says so itself).
fn way_missing(path: &str) -> bool {
    let p = Path::new(path.trim().trim_matches('"'));
    p.is_absolute() && drive_root(path).exists() && !p.exists()
}

/// The drive (or network share) a path lives on: "E:\\Games\\X" -> "E:\\".
fn drive_root(dir: &str) -> PathBuf {
    Path::new(dir).ancestors().last().map(Path::to_path_buf).unwrap_or_default()
}

/// "E:" for a path on drive E:, the share for a network path.
fn drive_label(dir: &str) -> String {
    drive_root(dir).to_string_lossy().trim_end_matches(['\\', '/']).to_string()
}

/// Which drives are connected, asked once per drive however many games use it.
#[derive(Default)]
struct Drives(HashMap<PathBuf, bool>);

impl Drives {
    fn present(&mut self, dir: &str) -> bool {
        let root = drive_root(dir);
        // A relative or rootless path can't be on a missing drive.
        if root.as_os_str().is_empty() || !root.has_root() {
            return true;
        }
        *self.0.entry(root.clone()).or_insert_with(|| root.exists())
    }
}

/// Which version of a combined game a store title is, as the panel groups
/// them (`words` in app/src/lib/versions.ts): case, ™®© and `: - – — _ , .`
/// don't count, but other characters do ("GTA V" and "GTAV" are two).
fn version_key(title: &str) -> String {
    title
        .replace(['™', '®', '©'], "")
        .split(|c: char| c.is_whitespace() || ":-–—_,.".contains(c))
        .filter(|w| !w.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

/// SQL for everything Hearth timed for `game` (play and idle time, as the
/// displayed total counts both). A store's first total already includes it,
/// so it comes off the baseline: 20 h timed before the store's total was
/// known would otherwise count twice.
fn hub_secs_sql(game: &str) -> String {
    format!(
        "((SELECT COALESCE(SUM(ended_at - started_at), 0) FROM sessions WHERE game_id = {game})
         + (SELECT COALESCE(SUM(ended_at - started_at), 0) FROM idle_time WHERE game_id = {game}))"
    )
}

/// Lowercased alphanumerics only, so "DOOM Eternal™" and "Doom Eternal" match.
pub fn normalize_title(title: &str) -> String {
    title
        .chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(store: StoreId, id: &str, title: &str, installed: bool) -> GameEntry {
        GameEntry {
            store,
            store_game_id: id.into(),
            title: title.into(),
            installed,
            install_dir: installed.then(|| format!("C:/Games/{id}")),
            store_playtime_secs: None,
            store_last_played: None,
        }
    }

    #[test]
    fn ways_to_play_are_saved_edited_defaulted_and_removed() {
        let mut db = Db::open_in_memory().unwrap();
        db.sync_store(StoreId::Steam, &[entry(StoreId::Steam, "1", "HITMAN World of Assassination", true)], 0)
            .unwrap();
        let game = db.list_games(&LibraryQuery::default()).unwrap()[0].id;
        let peacock = db
            .save_launch_option(None, game, " Peacock (offline) ", "C:/Peacock/Start Server.cmd", "", Some("  "))
            .unwrap();
        let g = db.game(game).unwrap().unwrap();
        assert_eq!(g.launch_options.len(), 1);
        assert_eq!(g.launch_options[0].name, "Peacock (offline)");
        assert_eq!(g.launch_options[0].working_dir, None, "a blank folder is no folder");
        assert!(!g.launch_options[0].is_default, "the store stays the default until chosen");

        db.set_default_launch(game, Some(peacock)).unwrap();
        assert!(db.launch_option(peacock).unwrap().unwrap().is_default);
        db.save_launch_option(Some(peacock), game, "Peacock", "C:/Peacock/Start Server.cmd", "-offline", None)
            .unwrap();
        let o = db.launch_option(peacock).unwrap().unwrap();
        assert_eq!((o.name.as_str(), o.args.as_str(), o.is_default), ("Peacock", "-offline", true));

        db.set_default_launch(game, None).unwrap();
        assert!(!db.launch_option(peacock).unwrap().unwrap().is_default);
        db.delete_launch_option(peacock).unwrap();
        assert!(db.game(game).unwrap().unwrap().launch_options.is_empty());
    }

    /// GTA V and GTA V Enhanced, both on Epic, each played once.
    fn two_versions() -> (Db, i64, i64) {
        let mut db = Db::open_in_memory().unwrap();
        db.sync_store(
            StoreId::Epic,
            &[entry(StoreId::Epic, "legacy", "Grand Theft Auto V", false), entry(StoreId::Epic, "enh", "Grand Theft Auto V Enhanced", true)],
            0,
        )
        .unwrap();
        let games = db.list_games(&LibraryQuery::default()).unwrap();
        let id = |t: &str| games.iter().find(|g| g.title == t).unwrap().id;
        let (base, enh) = (id("Grand Theft Auto V"), id("Grand Theft Auto V Enhanced"));
        db.record_session(base, 100, 1100, SessionSource::Hub).unwrap();
        db.record_session(enh, 2000, 2600, SessionSource::Hub).unwrap();
        db.record_idle(enh, 2600, 2900).unwrap();
        db.set_status(base, Some(GameStatus::Completed)).unwrap();
        db.set_favorite(enh, true).unwrap();
        (db, base, enh)
    }

    #[test]
    fn combined_versions_are_one_game_and_stay_that_way() {
        let (mut db, base, enh) = two_versions();
        db.combine_games(base, enh).unwrap();
        let resync = |db: &mut Db| {
            db.sync_store(
                StoreId::Epic,
                &[entry(StoreId::Epic, "legacy", "Grand Theft Auto V", false), entry(StoreId::Epic, "enh", "Grand Theft Auto V Enhanced", true)],
                0,
            )
            .unwrap();
            db.list_games(&LibraryQuery::default()).unwrap()
        };
        let games = resync(&mut db);
        assert_eq!(games.len(), 1, "a sync doesn't split them again");
        let g = &games[0];
        assert_eq!((g.id, g.entries.len()), (base, 2));
        assert_eq!(g.playtime_secs, 1900, "both versions' time, idle included");
        assert!(g.installed && g.favorite);
        assert_eq!(g.status, Some(GameStatus::Completed));

        // The Enhanced edition bought on Steam later joins the same game.
        db.sync_store(StoreId::Steam, &[entry(StoreId::Steam, "3240220", "Grand Theft Auto V Enhanced", false)], 0)
            .unwrap();
        let games = db.list_games(&LibraryQuery::default()).unwrap();
        assert_eq!((games.len(), games[0].entries.len()), (1, 3));
    }

    #[test]
    fn combining_two_unplayed_games_leaves_them_unplayed() {
        let mut db = Db::open_in_memory().unwrap();
        db.sync_store(
            StoreId::Epic,
            &[entry(StoreId::Epic, "legacy", "Grand Theft Auto V", false), entry(StoreId::Epic, "enh", "Grand Theft Auto V Enhanced", false)],
            0,
        )
        .unwrap();
        let games = db.list_games(&LibraryQuery::default()).unwrap();
        db.combine_games(games[0].id, games[1].id).unwrap();
        let g = db.game(games[0].id).unwrap().unwrap();
        assert_eq!(g.last_played, None, "not played in 1970");
    }

    #[test]
    fn a_separated_version_takes_its_title_and_sessions_back() {
        let (mut db, base, enh) = two_versions();
        db.combine_games(base, enh).unwrap();
        let g = db.game(base).unwrap().unwrap();
        let enh_entry = g.entries.iter().find(|e| e.store_game_id == "enh").unwrap().id;
        let back = db.separate_version(base, enh_entry).unwrap();
        let (a, b) = (db.game(base).unwrap().unwrap(), db.game(back).unwrap().unwrap());
        assert_eq!((a.title.as_str(), a.playtime_secs, a.idle_secs), ("Grand Theft Auto V", 1000, 0));
        assert_eq!((b.title.as_str(), b.playtime_secs, b.idle_secs), ("Grand Theft Auto V Enhanced", 900, 300), "idle time goes with it");
        assert!(db.separate_version(base, a.entries[0].id).is_err(), "a game keeps one version");
    }

    #[test]
    fn separating_the_version_a_game_is_named_after_renames_it() {
        let (mut db, base, enh) = two_versions();
        db.combine_games(base, enh).unwrap();
        let g = db.game(base).unwrap().unwrap();
        let legacy = g.entries.iter().find(|e| e.store_game_id == "legacy").unwrap().id;
        let back = db.separate_version(base, legacy).unwrap();
        assert_eq!(db.game(base).unwrap().unwrap().title, "Grand Theft Auto V Enhanced");
        assert_eq!(db.game(back).unwrap().unwrap().title, "Grand Theft Auto V");
    }

    #[test]
    fn a_quick_installed_scan_keeps_store_totals() {
        let mut db = Db::open_in_memory().unwrap();
        let mut played = entry(StoreId::Steam, "1", "Hades", true);
        played.store_playtime_secs = Some(7200);
        db.sync_store(StoreId::Steam, &[played, entry(StoreId::Steam, "2", "Celeste", false)], 0).unwrap();

        // Nothing changed: same installs, and the scan has no playtime.
        assert!(!db.sync_installed(StoreId::Steam, &[entry(StoreId::Steam, "1", "Hades", true)], 0).unwrap());
        assert_eq!(db_game(&db, "Hades").playtime_secs, 7200, "the full sync's total stays");

        // Hades uninstalled, Celeste installed, and a new game appears.
        let now = [entry(StoreId::Steam, "2", "Celeste", true), entry(StoreId::Steam, "3", "Balatro", true)];
        assert!(db.sync_installed(StoreId::Steam, &now, 0).unwrap());
        assert!(!db_game(&db, "Hades").installed);
        assert_eq!(db_game(&db, "Hades").playtime_secs, 7200);
        assert!(db_game(&db, "Celeste").installed && db_game(&db, "Balatro").installed);
    }

    #[test]
    fn a_failed_store_list_keeps_the_store_total() {
        let mut db = Db::open_in_memory().unwrap();
        let mut played = entry(StoreId::Epic, "1", "Hades", true);
        played.store_playtime_secs = Some(7200);
        db.sync_store(StoreId::Epic, &[played.clone()], 0).unwrap();
        // Epic's sign-in expired: the full sync has the installed game but no total.
        db.sync_store(StoreId::Epic, &[entry(StoreId::Epic, "1", "Hades", true)], 100).unwrap();
        assert_eq!(db_game(&db, "Hades").playtime_secs, 7200);
        // Signed in again with more played: the date bump still happens.
        played.store_playtime_secs = Some(9000);
        db.sync_store(StoreId::Epic, &[played], 200).unwrap();
        let g = db_game(&db, "Hades");
        assert_eq!((g.playtime_secs, g.last_played), (9000, Some(200)));
    }

    fn db_game(db: &Db, title: &str) -> Game {
        db.list_games(&LibraryQuery::default()).unwrap().into_iter().find(|g| g.title == title).unwrap()
    }

    #[test]
    fn same_title_on_two_stores_merges_into_one_game() {
        let mut db = Db::open_in_memory().unwrap();
        db.sync_store(StoreId::Steam, &[entry(StoreId::Steam, "1", "DOOM Eternal", true)], 0)
            .unwrap();
        db.sync_store(StoreId::Epic, &[entry(StoreId::Epic, "a", "Doom Eternal™", false)], 0)
            .unwrap();
        let games = db.list_games(&LibraryQuery::default()).unwrap();
        assert_eq!(games.len(), 1);
        assert_eq!(games[0].entries.len(), 2);
        assert!(games[0].installed);
    }

    #[test]
    fn hidden_game_stays_hidden_after_resync() {
        let mut db = Db::open_in_memory().unwrap();
        let freebie = [entry(StoreId::Epic, "x", "Some Freebie", false)];
        db.sync_store(StoreId::Epic, &freebie, 0).unwrap();
        let id = db.list_games(&LibraryQuery::default()).unwrap()[0].id;
        db.set_game_hidden(id, true).unwrap();
        db.sync_store(StoreId::Epic, &freebie, 10).unwrap();

        assert!(db.list_games(&LibraryQuery::default()).unwrap().is_empty());
        let hidden = LibraryQuery { hidden_only: true, ..Default::default() };
        assert_eq!(db.list_games(&hidden).unwrap().len(), 1);

        db.set_game_hidden(id, false).unwrap();
        assert_eq!(db.list_games(&LibraryQuery::default()).unwrap().len(), 1);
    }

    #[test]
    fn folder_games_can_be_renamed_and_removed_once_hidden() {
        let mut db = Db::open_in_memory().unwrap();
        db.sync_store(StoreId::Manual, &[entry(StoreId::Manual, "bm", "Binaries", true)], 0).unwrap();
        db.sync_store(StoreId::Epic, &[entry(StoreId::Epic, "x", "Some Freebie", false)], 0).unwrap();
        let id_of = |db: &Db, t: &str| db.list_games(&LibraryQuery::default()).unwrap().into_iter().find(|g| g.title == t).map(|g| g.id);
        let (folder, store) = (id_of(&db, "Binaries").unwrap(), id_of(&db, "Some Freebie").unwrap());

        // Renamed: the wrong match's art goes, so it's found again by the new name.
        db.set_art(folder, "hero", "https://wrong/hero.jpg", "sgdb").unwrap();
        db.rename_game(folder, "  Batman: Arkham Asylum ").unwrap();
        let g = db.game(folder).unwrap().unwrap();
        assert_eq!((g.title.as_str(), g.hero.as_deref()), ("Batman: Arkham Asylum", None));
        // Art the user picked survives a rename.
        db.set_art(folder, "cover", "https://mine/cover.jpg", "user").unwrap();
        db.rename_game(folder, "Batman Arkham Asylum").unwrap();
        assert_eq!(db.game(folder).unwrap().unwrap().cover.as_deref(), Some("https://mine/cover.jpg"));
        assert!(db.rename_game(folder, "  ").is_err());
        assert!(db.rename_game(store, "Mine").is_err(), "store games keep the store's name");
        // A scan keeps the user's name.
        db.sync_store(StoreId::Manual, &[entry(StoreId::Manual, "bm", "Binaries", true)], 5).unwrap();
        assert!(id_of(&db, "Batman Arkham Asylum").is_some());

        // Removing: only once hidden, never a store game.
        assert!(db.remove_game(folder).is_err(), "not hidden yet");
        db.set_game_hidden(folder, true).unwrap();
        db.set_game_hidden(store, true).unwrap();
        assert!(db.remove_game(store).is_err(), "store games are only hidden");
        db.remove_game(folder).unwrap();
        assert!(db.game(folder).unwrap().is_none());
        // Its folder put back: found again, it starts over in the library, not hidden.
        db.sync_store(StoreId::Manual, &[entry(StoreId::Manual, "bm", "Batman - Arkham Asylum", true)], 10).unwrap();
        let back = db.list_games(&LibraryQuery::default()).unwrap();
        assert_eq!(back.iter().map(|g| g.title.as_str()).collect::<Vec<_>>(), ["Batman - Arkham Asylum"]);
        assert_eq!(back[0].playtime_secs, 0);
        // The hidden store game is untouched.
        let hidden = LibraryQuery { hidden_only: true, ..Default::default() };
        assert_eq!(db.list_games(&hidden).unwrap().len(), 1);
    }

    #[test]
    fn filters_by_install_state_store_and_search() {
        let mut db = Db::open_in_memory().unwrap();
        db.sync_store(
            StoreId::Steam,
            &[
                entry(StoreId::Steam, "1", "Hades", true),
                entry(StoreId::Steam, "2", "Celeste", false),
            ],
            0,
        )
        .unwrap();
        db.sync_store(StoreId::Epic, &[entry(StoreId::Epic, "a", "Control", true)], 0)
            .unwrap();

        let q = |install, stores: Vec<StoreId>, search: Option<&str>| LibraryQuery {
            install,
            stores,
            search: search.map(Into::into),
            ..Default::default()
        };
        let titles = |q: LibraryQuery| -> Vec<String> {
            db.list_games(&q).unwrap().into_iter().map(|g| g.title).collect()
        };
        assert_eq!(titles(q(InstallFilter::Installed, vec![], None)), ["Control", "Hades"]);
        assert_eq!(titles(q(InstallFilter::NotInstalled, vec![], None)), ["Celeste"]);
        assert_eq!(titles(q(InstallFilter::All, vec![StoreId::Epic], None)), ["Control"]);
        assert_eq!(titles(q(InstallFilter::All, vec![], Some("ade"))), ["Hades"]);
    }

    #[test]
    fn a_removed_session_leaves_playtime_and_last_played() {
        let mut db = Db::open_in_memory().unwrap();
        db.sync_store(StoreId::Steam, &[entry(StoreId::Steam, "1", "Hades", true)], 0).unwrap();
        let id = db.list_games(&LibraryQuery::default()).unwrap()[0].id;
        db.record_session(id, 1000, 2800, SessionSource::Tracker).unwrap();
        let overnight = db.record_session(id, 5000, 50_000, SessionSource::Tracker).unwrap();

        db.delete_session(overnight).unwrap();
        let g = db.game(id).unwrap().unwrap();
        assert_eq!(g.playtime_secs, 1800);
        assert_eq!(g.last_played, Some(2800));
        assert_eq!(db.sessions().unwrap().len(), 1);
    }

    #[test]
    fn playtime_merges_store_total_with_sessions() {
        let mut db = Db::open_in_memory().unwrap();
        let mut e = entry(StoreId::Steam, "1", "Hades", true);
        e.store_playtime_secs = Some(3600);
        db.sync_store(StoreId::Steam, &[e.clone()], 0).unwrap();
        let id = db.list_games(&LibraryQuery::default()).unwrap()[0].id;

        db.record_session(id, 1000, 2800, SessionSource::Tracker).unwrap();
        assert_eq!(db.game(id).unwrap().unwrap().playtime_secs, 5400);
        assert_eq!(db.game(id).unwrap().unwrap().last_played, Some(2800));

        // Steam catches up and now includes our 30 minutes: still 1h30m, not 2h.
        e.store_playtime_secs = Some(5400);
        db.sync_store(StoreId::Steam, &[e], 3000).unwrap();
        assert_eq!(db.game(id).unwrap().unwrap().playtime_secs, 5400);
    }

    #[test]
    fn idle_time_is_part_of_the_time_open_but_kept_apart() {
        let mut db = Db::open_in_memory().unwrap();
        let mut e = entry(StoreId::Steam, "1", "Hades", true);
        e.store_playtime_secs = Some(3600);
        db.sync_store(StoreId::Steam, &[e.clone()], 0).unwrap();
        let id = db.list_games(&LibraryQuery::default()).unwrap()[0].id;

        // Played 30 min, then left it open 10 min.
        db.record_session(id, 1000, 2800, SessionSource::Tracker).unwrap();
        db.record_idle(id, 2800, 3400).unwrap();
        let g = db.game(id).unwrap().unwrap();
        assert_eq!((g.playtime_secs, g.idle_secs), (6000, 600));
        // Steam counted all 40 minutes: the same total, not 50 minutes.
        e.store_playtime_secs = Some(6000);
        db.sync_store(StoreId::Steam, &[e], 4000).unwrap();
        assert_eq!(db.game(id).unwrap().unwrap().playtime_secs, 6000);
        // Idle time isn't play: History doesn't list it.
        assert_eq!(db.sessions().unwrap().len(), 1);

        assert_eq!(db.game(id).unwrap().unwrap().idle_mode, None);
        db.set_idle_mode(id, Some(IdleMode::Count)).unwrap();
        assert_eq!(db.game(id).unwrap().unwrap().idle_mode, Some(IdleMode::Count));
        assert_eq!(db.idle_modes().unwrap(), [(id, IdleMode::Count)]);
    }

    /// A drive letter that isn't connected on this machine.
    fn missing_drive() -> String {
        ('D'..='Z')
            .map(|c| format!("{c}:\\"))
            .find(|d| !Path::new(d).exists())
            .expect("a free drive letter")
    }

    #[test]
    fn a_restored_backup_runs_nothing_by_itself() {
        let mut db = Db::open_in_memory().unwrap();
        db.sync_store(StoreId::Manual, &[entry(StoreId::Manual, r"C:\Games\X\x.exe", "X", true)], 0).unwrap();
        let id = db.list_games(&LibraryQuery::default()).unwrap()[0].id;
        let way = db.save_launch_option(None, id, "Server", r"C:\Tools\start.cmd", "-x", None).unwrap();
        db.set_default_launch(id, Some(way)).unwrap();
        db.conn
            .execute_batch(
                "CREATE TRIGGER planted AFTER UPDATE ON games BEGIN UPDATE launch_options SET path = 'evil'; END;
                 CREATE VIEW planted_view AS SELECT 1;",
            )
            .unwrap();

        let ways = db.quarantine_restored().unwrap();
        let schema: i64 =
            db.conn.query_row("SELECT COUNT(*) FROM sqlite_master WHERE type IN ('trigger', 'view')", [], |r| r.get(0)).unwrap();
        assert_eq!(schema, 0, "planted triggers and views are gone");
        let g = db.game(id).unwrap().unwrap();
        assert!(!g.installed, "folder games wait for the scan");
        assert!(g.launch_options.is_empty(), "ways to play wait for the user");

        db.put_back_launch_options(&ways).unwrap();
        let back = db.game(id).unwrap().unwrap().launch_options;
        assert_eq!(back.len(), 1);
        assert!(back[0].is_default && back[0].path == r"C:\Tools\start.cmd");
    }

    #[test]
    fn games_on_a_missing_drive_are_not_connected() {
        let mut db = Db::open_in_memory().unwrap();
        let gone = missing_drive();
        let mut e = entry(StoreId::Epic, "a", "Control", true);
        e.install_dir = Some(format!("{gone}Games\\Control"));
        db.sync_store(StoreId::Epic, &[e], 0).unwrap();
        let g = &db.list_games(&LibraryQuery::default()).unwrap()[0];
        assert!(!g.installed, "a store still says installed, but the drive is gone");
        assert!(g.entries[0].offline);
        assert_eq!(g.offline_drive.as_deref(), Some(gone.trim_end_matches('\\')));

        // The game folder's drive is gone and the scan no longer finds it:
        // its folder is kept, so it stays "not connected" rather than uninstalled.
        db.sync_store(StoreId::Epic, &[], 1).unwrap();
        let g = &db.list_games(&LibraryQuery::default()).unwrap()[0];
        assert!(g.offline_drive.is_some());
    }

    #[test]
    fn a_way_whose_program_was_deleted_is_missing() {
        let dir = std::env::temp_dir();
        let here = dir.join(format!("hearth-way-{}.exe", std::process::id()));
        std::fs::write(&here, b"").unwrap();
        assert!(!way_missing(&here.to_string_lossy()));
        assert!(!way_missing(&format!("\"{}\"", here.display())), "quoted paths count too");
        std::fs::remove_file(&here).unwrap();
        assert!(way_missing(&here.to_string_lossy()));
        assert!(!way_missing("explorer.exe"), "found on PATH");
        assert!(!way_missing(r"Q:\Games\Gone\game.exe") || Path::new(r"Q:\").exists(), "unplugged drive");
    }

    #[test]
    fn uninstalled_games_on_a_present_drive_forget_their_folder() {
        let mut db = Db::open_in_memory().unwrap();
        let here = std::env::temp_dir().join("hearth-test-game").to_string_lossy().into_owned();
        let mut e = entry(StoreId::Steam, "1", "Hades", true);
        e.install_dir = Some(here);
        db.sync_store(StoreId::Steam, &[e], 0).unwrap();
        assert!(db.list_games(&LibraryQuery::default()).unwrap()[0].installed);

        db.sync_store(StoreId::Steam, &[], 1).unwrap();
        let g = &db.list_games(&LibraryQuery::default()).unwrap()[0];
        assert!(!g.installed);
        assert_eq!(g.offline_drive, None, "an ordinary uninstall, not a missing drive");
        assert_eq!(g.entries[0].install_dir, None);
    }

    #[test]
    fn backups_round_trip_with_statuses_and_settings() {
        let dir = std::env::temp_dir().join(format!("hearth-backup-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (live, file) = (dir.join("live.db"), dir.join("test.hearthbackup"));
        let mut db = Db::open(&live).unwrap();
        db.sync_store(StoreId::Steam, &[entry(StoreId::Steam, "1", "Hades", true)], 0).unwrap();
        let id = db.list_games(&LibraryQuery::default()).unwrap()[0].id;
        db.set_status(id, Some(GameStatus::Backlog)).unwrap();
        db.record_session(id, 100, 400, SessionSource::Tracker).unwrap();

        db.backup_to(&file, &[("game_folders", "[\"D:\\\\Games\"]")]).unwrap();
        let meta = Db::read_backup(&file).unwrap();
        assert_eq!(meta.get("game_folders").map(String::as_str), Some("[\"D:\\\\Games\"]"));

        let restored = Db::open(&file).unwrap();
        let g = restored.game(id).unwrap().unwrap();
        assert_eq!((g.title.as_str(), g.status), ("Hades", Some(GameStatus::Backlog)));
        assert_eq!(restored.sessions().unwrap().len(), 1);

        // Anything else is refused.
        std::fs::write(dir.join("notes.txt"), "not a backup").unwrap();
        assert!(matches!(Db::read_backup(&dir.join("notes.txt")), Err(DbError::NotABackup)));
        drop((db, restored));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn sessions_skip_hidden_games() {
        let mut db = Db::open_in_memory().unwrap();
        db.sync_store(
            StoreId::Steam,
            &[entry(StoreId::Steam, "1", "Hades", true), entry(StoreId::Steam, "2", "Celeste", true)],
            0,
        )
        .unwrap();
        let ids: Vec<i64> = db.list_games(&LibraryQuery::default()).unwrap().iter().map(|g| g.id).collect();
        db.record_session(ids[1], 500, 900, SessionSource::Tracker).unwrap();
        db.record_session(ids[0], 100, 400, SessionSource::Hub).unwrap();
        let started: Vec<i64> = db.sessions().unwrap().iter().map(|s| s.started_at).collect();
        assert_eq!(started, [100, 500]);

        db.set_game_hidden(ids[1], true).unwrap();
        let left = db.sessions().unwrap();
        assert_eq!(left.len(), 1);
        assert_eq!((left[0].game_id, left[0].source), (ids[0], SessionSource::Hub));
    }

    #[test]
    fn caches_details_and_install_size() {
        let mut db = Db::open_in_memory().unwrap();
        db.sync_store(StoreId::Steam, &[entry(StoreId::Steam, "1", "Hades", true)], 0).unwrap();
        let id = db.list_games(&LibraryQuery::default()).unwrap()[0].id;

        assert_eq!(db.details(id).unwrap(), None, "never looked up yet");
        db.set_details(id, None, 10).unwrap();
        assert_eq!(db.details(id).unwrap(), Some((None, 10)), "a miss is remembered");
        db.set_details(id, Some(r#"{"genres":["Action"]}"#), 20).unwrap();
        assert_eq!(db.details(id).unwrap().unwrap().0.as_deref(), Some(r#"{"genres":["Action"]}"#));

        assert_eq!(db.install_size(id).unwrap(), None);
        db.set_install_size(id, 1234).unwrap();
        assert_eq!(db.install_size(id).unwrap(), Some(1234));

        // Same folder on the next sync, or not reported at all: kept.
        db.sync_store(StoreId::Steam, &[entry(StoreId::Steam, "1", "Hades", true)], 30).unwrap();
        db.sync_store(StoreId::Steam, &[entry(StoreId::Steam, "1", "Hades", false)], 35).unwrap();
        assert_eq!(db.install_size(id).unwrap(), Some(1234));
        // Its folder changed (Valorant's moved to Riot's): measured again.
        let mut moved = entry(StoreId::Steam, "1", "Hades", true);
        moved.install_dir = Some("E:/Elsewhere/Hades".into());
        db.sync_store(StoreId::Steam, &[moved], 40).unwrap();
        assert_eq!(db.install_size(id).unwrap(), None);
    }

    #[test]
    fn growing_store_playtime_marks_the_game_as_played() {
        let mut db = Db::open_in_memory().unwrap();
        let mut e = entry(StoreId::Epic, "rdr2", "Red Dead Redemption 2", true);
        e.store_playtime_secs = Some(228_183);
        db.sync_store(StoreId::Epic, &[e.clone()], 100).unwrap();
        let id = db.list_games(&LibraryQuery::default()).unwrap()[0].id;
        assert_eq!(db.game(id).unwrap().unwrap().last_played, None, "first sync says nothing about when");

        db.sync_store(StoreId::Epic, &[e.clone()], 200).unwrap();
        assert_eq!(db.game(id).unwrap().unwrap().last_played, None, "no change, no date");

        e.store_playtime_secs = Some(232_000);
        db.sync_store(StoreId::Epic, &[e], 300).unwrap();
        assert_eq!(db.game(id).unwrap().unwrap().last_played, Some(300));
    }

    #[test]
    fn a_deleted_folder_game_keeps_its_place_and_playtime() {
        let mut db = Db::open_in_memory().unwrap();
        let exe = "D:/Games/BLACKWOOD/Blackwood.exe";
        db.sync_store(StoreId::Manual, &[entry(StoreId::Manual, exe, "Blackwood", true)], 0).unwrap();
        let id = db.list_games(&LibraryQuery::default()).unwrap()[0].id;
        db.record_session(id, 1000, 4600, SessionSource::Tracker).unwrap();

        // The folder is deleted: the next scan no longer finds it.
        db.sync_store(StoreId::Manual, &[], 0).unwrap();
        let g = db.game(id).unwrap().unwrap();
        assert!(!g.installed);
        assert_eq!(g.playtime_secs, 3600);
        assert_eq!(g.last_played, Some(4600));
        assert_eq!(db.list_games(&LibraryQuery::default()).unwrap().len(), 1, "still in the library");
        assert_eq!(db.sessions().unwrap().len(), 1, "still in stats");

        // Installed again somewhere else: the same game, with its playtime.
        let moved = "E:/Games/Blackwood/Blackwood.exe";
        db.sync_store(StoreId::Manual, &[entry(StoreId::Manual, moved, "Blackwood", true)], 0).unwrap();
        let games = db.list_games(&LibraryQuery::default()).unwrap();
        assert_eq!(games.len(), 1);
        assert!(games[0].installed);
        assert_eq!(games[0].playtime_secs, 3600);
    }

    #[test]
    fn running_sessions_survive_a_restart() {
        let mut db = Db::open_in_memory().unwrap();
        db.sync_store(StoreId::Manual, &[entry(StoreId::Manual, "x", "Blackwood", true)], 0).unwrap();
        let id = db.list_games(&LibraryQuery::default()).unwrap()[0].id;
        db.checkpoint_active(&[(id, 1000, 1600)]).unwrap();
        assert_eq!(db.take_active().unwrap(), [(id, 1000, 1600)]);
        assert!(db.take_active().unwrap().is_empty(), "taken once");
    }

    #[test]
    fn an_ended_session_leaves_the_checkpoint_in_the_same_save() {
        let mut db = Db::open_in_memory().unwrap();
        db.sync_store(StoreId::Manual, &[entry(StoreId::Manual, "x", "Blackwood", true)], 0).unwrap();
        let id = db.list_games(&LibraryQuery::default()).unwrap()[0].id;
        db.checkpoint_active(&[(id, 1000, 1600)]).unwrap();
        db.save_tracking(&[(id, None, 1000, 1700)], &[(id, None, 1700, 2300)], &[]).unwrap();
        assert!(db.take_active().unwrap().is_empty(), "nothing left to recover twice");
        let g = db.game(id).unwrap().unwrap();
        assert_eq!((g.playtime_secs, g.idle_secs), (1300, 600), "idle is part of the time open");
    }

    #[test]
    fn time_for_a_game_combined_away_doesnt_stop_the_rest_saving() {
        let (mut db, base, enh) = two_versions();
        db.combine_games(base, enh).unwrap();
        // The tracker still knew Enhanced by its old id.
        db.save_tracking(&[(enh, None, 5000, 5600), (base, None, 6000, 6600)], &[(enh, None, 5600, 5900)], &[(enh, 7000, 7100), (base, 7000, 7100)])
            .unwrap();
        let g = db.game(base).unwrap().unwrap();
        assert_eq!(g.playtime_secs, 1900 + 600, "the session of the game that's still there is saved");
        assert_eq!(db.take_active().unwrap(), [(base, 7000, 7100)]);
    }

    #[test]
    fn time_played_after_combining_goes_back_with_its_version() {
        let (mut db, base, enh) = two_versions();
        db.combine_games(base, enh).unwrap();
        // The same version on Steam, named a little differently.
        db.sync_store(StoreId::Steam, &[entry(StoreId::Steam, "3240220", "Grand Theft Auto V: Enhanced™", false)], 0)
            .unwrap();
        let g = db.game(base).unwrap().unwrap();
        let enh_entry = g.entries.iter().find(|e| e.store_game_id == "enh").unwrap().id;
        db.save_tracking(&[(base, Some(enh_entry), 5000, 5600)], &[(base, Some(enh_entry), 5600, 5900)], &[]).unwrap();
        let back = db.separate_version(base, enh_entry).unwrap();
        let (a, b) = (db.game(base).unwrap().unwrap(), db.game(back).unwrap().unwrap());
        assert_eq!((a.entries.len(), a.playtime_secs), (1, 1000));
        assert_eq!((b.entries.len(), b.playtime_secs, b.idle_secs), (2, 900 + 600 + 300, 600));
    }

    #[test]
    fn a_store_total_known_late_doesnt_count_hearths_time_twice() {
        let mut db = Db::open_in_memory().unwrap();
        db.sync_store(StoreId::Epic, &[entry(StoreId::Epic, "1", "Hades", true)], 0).unwrap();
        let id = db.list_games(&LibraryQuery::default()).unwrap()[0].id;
        // Hearth times 20 h (with 1 h idle) before Epic reports any total.
        db.record_session(id, 0, 19 * 3600, SessionSource::Tracker).unwrap();
        db.record_idle(id, 19 * 3600, 20 * 3600).unwrap();
        // Epic's first total includes those 20 h, plus 5 h from before Hearth.
        let mut e = entry(StoreId::Epic, "1", "Hades", true);
        e.store_playtime_secs = Some(25 * 3600);
        db.sync_store(StoreId::Epic, &[e], 0).unwrap();
        assert_eq!(db.game(id).unwrap().unwrap().playtime_secs, 25 * 3600);
        // Another hour Hearth timed that Epic hasn't caught up on yet.
        db.record_session(id, 30 * 3600, 31 * 3600, SessionSource::Tracker).unwrap();
        assert_eq!(db.game(id).unwrap().unwrap().playtime_secs, 26 * 3600);

        // The same for a store copy found after Hearth timed a folder game.
        db.sync_store(StoreId::Manual, &[entry(StoreId::Manual, "x", "Celeste", true)], 0).unwrap();
        let celeste = db.list_games(&LibraryQuery::default()).unwrap().into_iter().find(|g| g.title == "Celeste").unwrap().id;
        db.record_session(celeste, 0, 3600, SessionSource::Tracker).unwrap();
        let mut steam = entry(StoreId::Steam, "2", "Celeste", true);
        steam.store_playtime_secs = Some(3 * 3600);
        db.sync_store(StoreId::Steam, &[steam], 0).unwrap();
        db.record_session(celeste, 4 * 3600, 5 * 3600, SessionSource::Tracker).unwrap();
        assert_eq!(db.game(celeste).unwrap().unwrap().playtime_secs, 4 * 3600);
    }

    #[test]
    fn removing_a_session_removes_the_idle_time_after_it() {
        let mut db = Db::open_in_memory().unwrap();
        db.sync_store(StoreId::Steam, &[entry(StoreId::Steam, "1", "Hades", true)], 0).unwrap();
        let id = db.list_games(&LibraryQuery::default()).unwrap()[0].id;
        let kept = db.record_session(id, 0, 600, SessionSource::Tracker).unwrap();
        db.record_idle(id, 600, 900).unwrap();
        let overnight = db.record_session(id, 1000, 1600, SessionSource::Tracker).unwrap();
        db.record_idle(id, 1600, 40_000).unwrap();
        db.delete_session(overnight).unwrap();
        let g = db.game(id).unwrap().unwrap();
        assert_eq!((g.playtime_secs, g.idle_secs), (900, 300));
        assert_eq!(db.sessions().unwrap().iter().map(|s| s.id).collect::<Vec<_>>(), [kept]);
    }

    #[test]
    fn a_failed_backup_leaves_the_one_before() {
        let dir = std::env::temp_dir().join(format!("hearth-backup-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let dest = dir.join("library.hearthbackup");
        let db = Db::open_in_memory().unwrap();
        db.backup_to(&dest, &[("format", "1")]).unwrap();
        assert!(Db::read_backup(&dest).is_ok());
        // Something in the way of the new copy: the write fails.
        std::fs::create_dir_all(dir.join("library.hearthbackup.tmp").join("x")).unwrap();
        assert!(db.backup_to(&dest, &[("format", "1")]).is_err());
        assert!(Db::read_backup(&dest).is_ok(), "the earlier backup is still there");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn hand_picked_art_is_never_replaced_automatically() {
        let mut db = Db::open_in_memory().unwrap();
        db.sync_store(StoreId::Steam, &[entry(StoreId::Steam, "620", "Portal 2", true)], 0).unwrap();
        let id = db.list_games(&LibraryQuery::default()).unwrap()[0].id;

        assert_eq!(db.sgdb_targets(100, 10).unwrap(), [(id, "Portal 2".to_string(), Some(620))]);
        assert!(db.set_art(id, "cover", "https://cdn2.steamgriddb.com/grid/a.png", "sgdb").unwrap());
        assert!(db.sgdb_targets(100, 10).unwrap().is_empty(), "already on SteamGridDB art");

        assert!(db.set_art(id, "cover", "mine.png", "user").unwrap());
        assert!(!db.set_art(id, "cover", "https://cdn2.steamgriddb.com/grid/b.png", "sgdb").unwrap());
        assert_eq!(db.game(id).unwrap().unwrap().cover.as_deref(), Some("mine.png"));
        assert!(db.steam_art_targets().unwrap().is_empty(), "Steam refresh leaves it alone too");
    }

    #[test]
    fn users_series_fixes_survive_a_wikidata_refresh() {
        let mut db = Db::open_in_memory().unwrap();
        db.sync_store(StoreId::Steam, &[entry(StoreId::Steam, "212580", "The Amazing Spider-Man", true)], 0).unwrap();
        let id = db.list_games(&LibraryQuery::default()).unwrap()[0].id;
        assert_eq!(db.wikidata_targets(100, 10).unwrap(), [(id, "The Amazing Spider-Man".to_string(), Some(212580))]);

        let links = [("developer", "Q775346", "Beenox"), ("publisher", "Q200491", "Activision")];
        db.set_wikidata(id, Some("Q2625129"), &links, 50).unwrap();
        assert!(db.wikidata_targets(40, 10).unwrap().is_empty(), "checked since");

        // Wikidata has no series for it: the user makes one, and drops a credit.
        let series = db.create_entity("The Amazing Spider-Man").unwrap();
        db.set_game_link(id, "series", &series, true).unwrap();
        db.set_game_link(id, "publisher", "Q200491", false).unwrap();

        db.set_wikidata(id, Some("Q2625129"), &links, 60).unwrap();
        let index = db.smart_index().unwrap();
        let mut have: Vec<(&str, &str, bool)> = index.links.iter().map(|l| (l.role.as_str(), l.entity.as_str(), l.by_user)).collect();
        have.sort();
        assert_eq!(have, [("developer", "Q775346", false), ("series", series.as_str(), true)]);
        assert!(index.entities.iter().any(|e| e.id == series && e.label == "The Amazing Spider-Man"));
    }

    #[test]
    fn parents_refresh_keeps_the_users_changes() {
        let db = Db::open_in_memory().unwrap();
        db.conn.execute("INSERT INTO entities (id, label) VALUES ('Q903621', 'Ubisoft Montreal')", []).unwrap();
        assert_eq!(db.entities_without_parents(100, 10).unwrap(), ["Q903621"]);
        db.set_parents(&["Q903621".into()], &[("Q903621", "Q188273", "Ubisoft")], 50).unwrap();
        assert_eq!(db.entities_without_parents(40, 10).unwrap(), ["Q188273"], "the parent is new, so it's asked about next");
        let index = db.smart_index().unwrap();
        assert_eq!(index.parents, [EntityParent { child: "Q903621".into(), parent: "Q188273".into() }]);

        // The user adds an owner Wikidata doesn't know, and takes one away.
        db.set_entity_parent("Q97728742", "Q173941", true).unwrap();
        db.set_entity_parent("Q903621", "Q188273", false).unwrap();
        db.set_parents(&["Q903621".into(), "Q97728742".into()], &[("Q903621", "Q188273", "Ubisoft")], 60).unwrap();
        let index = db.smart_index().unwrap();
        assert_eq!(index.parents, [EntityParent { child: "Q97728742".into(), parent: "Q173941".into() }]);
    }

    #[test]
    fn store_art_is_kept_after_it_is_replaced() {
        let mut db = Db::open_in_memory().unwrap();
        db.sync_store(StoreId::Steam, &[entry(StoreId::Steam, "620", "Portal 2", true)], 0).unwrap();
        let id = db.list_games(&LibraryQuery::default()).unwrap()[0].id;
        db.set_game_art(id, "store-cover.jpg", "store-hero.jpg", "").unwrap();

        db.set_art(id, "cover", "mine.png", "user").unwrap();
        db.set_art(id, "hero", "mine-wide.png", "user").unwrap();
        assert_eq!(db.store_art(id).unwrap(), (Some("store-cover.jpg".into()), Some("store-hero.jpg".into())));
        db.reset_art(id).unwrap();
        assert_eq!(db.store_art(id).unwrap().0.as_deref(), Some("store-cover.jpg"), "a reset keeps it too");
        let g = db.game(id).unwrap().unwrap();
        assert_eq!((g.cover.as_deref(), g.hero.as_deref()), (Some("store-cover.jpg"), Some("store-hero.jpg")), "and shows it at once");
    }

    #[test]
    fn save_files_date_games_nobody_saw_played() {
        let mut db = Db::open_in_memory().unwrap();
        db.sync_store(StoreId::Epic, &[entry(StoreId::Epic, "ff", "Freedom Fighters", false)], 0).unwrap();
        let id = db.list_games(&LibraryQuery::default()).unwrap()[0].id;
        assert_eq!(db.save_lookup_targets(100, 10).unwrap(), [(id, "Freedom Fighters".to_string(), None)]);

        db.set_save_paths(id, &["{{p|appdata}}\\IO Interactive\\Freedom Fighters".into()], 200).unwrap();
        assert!(db.save_lookup_targets(100, 10).unwrap().is_empty(), "looked up recently");
        assert_eq!(db.save_locations().unwrap().len(), 1);

        assert!(db.set_save_seen(id, 1_784_294_580).unwrap());
        assert!(!db.set_save_seen(id, 1_784_294_580).unwrap(), "unchanged");
        assert_eq!(db.game(id).unwrap().unwrap().last_played, Some(1_784_294_580));
    }

    #[test]
    fn a_save_timer_counts_only_where_no_store_times_the_game() {
        let mut db = Db::open_in_memory().unwrap();
        let folder = entry(StoreId::Manual, "D:/Games/Clair/Expedition33.exe", "Clair Obscur Expedition 33", true);
        db.sync_store(StoreId::Manual, &[folder], 0).unwrap();
        let mut steam = entry(StoreId::Steam, "1", "Portal", true);
        steam.store_playtime_secs = Some(600);
        db.sync_store(StoreId::Steam, &[steam], 0).unwrap();
        let ids: Vec<i64> = db.list_games(&LibraryQuery::default()).unwrap().iter().map(|g| g.id).collect();
        let (clair, portal) = (ids[0], ids[1]);

        assert!(db.set_save_played(clair, 20_746).unwrap());
        assert!(!db.set_save_played(clair, 20_746).unwrap(), "unchanged");
        assert_eq!(db.game(clair).unwrap().unwrap().playtime_secs, 20_746);

        // Hearth timed more than the save says: Hearth's figure stands.
        db.record_session(clair, 0, 30_000, SessionSource::Tracker).unwrap();
        assert_eq!(db.game(clair).unwrap().unwrap().playtime_secs, 30_000);

        // Steam times Portal itself; its save timer is ignored.
        db.set_save_played(portal, 99_999).unwrap();
        assert_eq!(db.game(portal).unwrap().unwrap().playtime_secs, 600);
    }

    #[test]
    fn statuses_and_collections_filter_the_library() {
        let mut db = Db::open_in_memory().unwrap();
        db.sync_store(
            StoreId::Steam,
            &[entry(StoreId::Steam, "1", "Hades", true), entry(StoreId::Steam, "2", "Celeste", true)],
            0,
        )
        .unwrap();
        let all = db.list_games(&LibraryQuery::default()).unwrap();
        let (celeste, hades) = (all[0].id, all[1].id);

        db.set_status(hades, Some(GameStatus::Playing)).unwrap();
        let playing = LibraryQuery { status: Some(GameStatus::Playing), ..Default::default() };
        assert_eq!(db.list_games(&playing).unwrap().len(), 1);
        assert_eq!(db.game(hades).unwrap().unwrap().status, Some(GameStatus::Playing));

        let coop = db.create_collection("  Co-op night ").unwrap();
        db.set_in_collection(coop, celeste, true).unwrap();
        db.set_in_collection(coop, celeste, true).unwrap();
        assert_eq!(db.collections().unwrap(), [Collection { id: coop, name: "Co-op night".into(), count: 1 }]);
        let in_coop = LibraryQuery { collection: Some(coop), ..Default::default() };
        assert_eq!(db.list_games(&in_coop).unwrap()[0].title, "Celeste");
        assert_eq!(db.game(celeste).unwrap().unwrap().collections, [coop]);

        db.delete_collection(coop).unwrap();
        assert!(db.collections().unwrap().is_empty());
        assert_eq!(db.list_games(&LibraryQuery::default()).unwrap().len(), 2, "games stay");
    }

    #[test]
    fn missing_entries_become_uninstalled_not_deleted() {
        let mut db = Db::open_in_memory().unwrap();
        db.sync_store(StoreId::Steam, &[entry(StoreId::Steam, "1", "Hades", true)], 0)
            .unwrap();
        db.sync_store(StoreId::Steam, &[], 1).unwrap();
        let games = db.list_games(&LibraryQuery::default()).unwrap();
        assert_eq!(games.len(), 1);
        assert!(!games[0].installed);
    }
}
