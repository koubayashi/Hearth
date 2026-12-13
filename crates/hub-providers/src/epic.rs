//! Epic Games: installed games from the launcher's local manifests, plus the
//! owned library and playtime from Epic's web services once signed in.
//!
//! Uses the same launcher OAuth client and endpoints as Playnite's Epic plugin
//! and legendary: sign in on epicgames.com, trade the one-time authorization
//! code for tokens, then read library items, playtime and catalog details.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use anyhow::{anyhow, bail, Context};
use async_trait::async_trait;
use hub_core::{GameEntry, StoreId};
use hub_launch::LaunchAction;
use serde::{Deserialize, Serialize};

use crate::{Artwork, LibraryProvider, Locked};

const CLIENT_ID: &str = "34a02cf8f4414e29b15921876da36f9a";
/// base64("34a02cf8f4414e29b15921876da36f9a:daafbccc737745039dffe53d94fc76cf"),
/// the Epic Games Launcher's public client credentials.
const CLIENT_AUTH: &str = "basic MzRhMDJjZjhmNDQxNGUyOWIxNTkyMTg3NmRhMzZmOWE6ZGFhZmJjY2M3Mzc3NDUwMzlkZmZlNTNkOTRmYzc2Y2Y=";
const OAUTH_URL: &str = "https://account-public-service-prod03.ol.epicgames.com/account/api/oauth/token";
const LIBRARY_URL: &str =
    "https://library-service.live.use1a.on.epicgames.com/library/api/public/items?includeMetadata=true&platform=Windows";
const PLAYTIME_URL: &str = "https://library-service.live.use1a.on.epicgames.com/library/api/public/playtime/account";
const CATALOG_URL: &str = "https://catalog-public-service-prod06.ol.epicgames.com/catalog/api/shared/namespace";

/// The session (or one-time code) was rejected; a fresh sign-in is needed.
pub const SESSION_EXPIRED: &str = "Your Epic sign-in expired. Sign in again in Settings.";

/// Where the user signs in. After login Epic shows a JSON page containing
/// `authorizationCode`, which the app's login window picks up.
pub fn login_url() -> String {
    let redirect = format!("https://www.epicgames.com/id/api/redirect?clientId={CLIENT_ID}&responseType=code");
    format!(
        "https://www.epicgames.com/id/login?redirectUrl={}",
        redirect.replace(':', "%3A").replace('/', "%2F").replace('?', "%3F").replace('=', "%3D").replace('&', "%26")
    )
}

/// Pulls the code out of the redirect page's JSON body, if present.
pub fn code_from_redirect_body(body: &str) -> Option<String> {
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Redirect {
        authorization_code: Option<String>,
    }
    serde_json::from_str::<Redirect>(body.trim()).ok()?.authorization_code.filter(|c| !c.is_empty())
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Session {
    pub access_token: String,
    pub refresh_token: String,
    pub account_id: String,
    #[serde(default, rename = "displayName")]
    pub display_name: Option<String>,
    /// Unix seconds.
    pub expires_at_unix: i64,
    /// When the refresh token itself runs out (unix seconds); 0 if unknown.
    #[serde(default)]
    pub refresh_expires_at_unix: i64,
}

#[derive(Deserialize)]
struct TokenResponse {
    access_token: String,
    refresh_token: String,
    account_id: String,
    #[serde(rename = "displayName")]
    display_name: Option<String>,
    expires_in: i64,
    #[serde(default)]
    refresh_expires: i64,
}

/// Game identity in Epic: all three parts are needed to launch.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct EpicId {
    pub namespace: String,
    pub catalog_item_id: String,
    pub app_name: String,
}

impl EpicId {
    pub fn encode(&self) -> String {
        format!("{}:{}:{}", self.namespace, self.catalog_item_id, self.app_name)
    }

    pub fn decode(s: &str) -> Option<Self> {
        let mut it = s.splitn(3, ':');
        Some(Self {
            namespace: it.next()?.to_string(),
            catalog_item_id: it.next()?.to_string(),
            app_name: it.next()?.to_string(),
        })
    }

    fn launcher_uri(&self, action: &str) -> String {
        format!(
            "com.epicgames.launcher://apps/{}%3A{}%3A{}?action={action}&silent=true",
            // Encoded: the ids may come from a restored backup, and must not add parameters.
            encode(&self.namespace),
            encode(&self.catalog_item_id),
            encode(&self.app_name)
        )
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct CatalogEntry {
    title: String,
    is_game: bool,
    cover: Option<String>,
    hero: Option<String>,
    logo: Option<String>,
    #[serde(default)]
    description: Option<String>,
    /// Fetched since descriptions were kept; older cache entries are fetched
    /// once more.
    #[serde(default)]
    described: bool,
}

pub type SessionHook = Box<dyn Fn(Option<&Session>) + Send + Sync>;

pub struct Epic {
    /// The old launcher's install records (one .item file per game).
    manifests: PathBuf,
    /// The new launcher's data folder (since December 2026): its install
    /// list, last played, and the old records it took over.
    eglv2: Option<PathBuf>,
    catalog_cache: PathBuf,
    http: reqwest::Client,
    session: Mutex<Option<Session>>,
    catalog: Mutex<HashMap<String, CatalogEntry>>,
    on_session: SessionHook,
    /// One renewal at a time: Epic replaces the refresh token on every
    /// renewal, so two at once would leave one holding a dead token.
    renewing: tokio::sync::Mutex<()>,
}

impl Epic {
    /// `data_dir` holds the catalog cache; `on_session` persists sign-in changes.
    pub fn new(data_dir: &Path, session: Option<Session>, on_session: SessionHook) -> Self {
        let catalog_cache = data_dir.join("epic-catalog.json");
        let catalog = std::fs::read_to_string(&catalog_cache)
            .ok()
            .and_then(|t| serde_json::from_str(&t).ok())
            .unwrap_or_default();
        Self {
            manifests: PathBuf::from(r"C:\ProgramData\Epic\EpicGamesLauncher\Data\Manifests"),
            eglv2: std::env::var_os("LOCALAPPDATA").map(|d| PathBuf::from(d).join("com.epicgames.eglv2")),
            catalog_cache,
            http: crate::http_client("Hearth/0.1 (+https://github.com)"),
            session: Mutex::new(session),
            catalog: Mutex::new(catalog),
            on_session,
            renewing: tokio::sync::Mutex::new(()),
        }
    }

    /// When each game was last played: from the old launcher's logs and the
    /// new launcher's last-played.json, the later of the two.
    fn last_played(&self) -> HashMap<String, i64> {
        let mut out = crate::epic_logs::log_dir().map(|d| crate::epic_logs::last_played(&d)).unwrap_or_default();
        let new = self.eglv2.as_ref().and_then(|d| std::fs::read_to_string(d.join("last-played.json")).ok());
        for (id, at) in new.map(|t| crate::epic_logs::last_played_json(&t)).unwrap_or_default() {
            let e = out.entry(id).or_insert(at);
            *e = (*e).max(at);
        }
        out
    }

    pub fn account_name(&self) -> Option<String> {
        self.session.locked().as_ref().map(|s| s.display_name.clone().unwrap_or_else(|| s.account_id.clone()))
    }

    /// Forgets the session locally and revokes it on Epic's side.
    pub async fn sign_out(&self) {
        let old = self.session.locked().take();
        (self.on_session)(None);
        if let Some(s) = old {
            let url = format!(
                "https://account-public-service-prod03.ol.epicgames.com/account/api/oauth/sessions/kill/{}",
                s.access_token
            );
            let _ = self.http.delete(url).bearer_auth(&s.access_token).send().await;
        }
    }

    /// Forget the session locally without contacting Epic.
    pub fn forget(&self) {
        self.drop_session();
    }

    fn drop_session(&self) {
        *self.session.locked() = None;
        (self.on_session)(None);
    }

    /// Exchanges the one-time code from the login page for a session.
    pub async fn sign_in(&self, code: &str) -> anyhow::Result<()> {
        let s = self.token(&[("grant_type", "authorization_code"), ("code", code.trim())]).await?;
        self.store(s);
        Ok(())
    }

    async fn token(&self, form: &[(&str, &str)]) -> anyhow::Result<Session> {
        let mut body: Vec<(&str, &str)> = form.to_vec();
        body.push(("token_type", "eg1"));
        let res = self
            .http
            .post(OAUTH_URL)
            .header("Authorization", CLIENT_AUTH)
            .form(&body)
            .send()
            .await?;
        if matches!(res.status().as_u16(), 400 | 401) {
            bail!(SESSION_EXPIRED);
        }
        if !res.status().is_success() {
            bail!("Epic sign-in failed ({}). Try again later.", res.status());
        }
        let t: TokenResponse = res.json().await?;
        Ok(Session {
            access_token: t.access_token,
            refresh_token: t.refresh_token,
            account_id: t.account_id,
            display_name: t.display_name,
            expires_at_unix: now() + t.expires_in,
            refresh_expires_at_unix: if t.refresh_expires > 0 { now() + t.refresh_expires } else { 0 },
        })
    }

    /// Saves under the lock, as `renew` does, so a renewal finishing at the
    /// same time can't leave memory and Credential Manager on different sessions.
    fn store(&self, s: Session) {
        let mut current = self.session.locked();
        (self.on_session)(Some(&s));
        *current = Some(s);
    }

    /// Renews the session ahead of time so the refresh token never ages out
    /// while Hearth runs. Returns
    /// when the refresh token now expires, or None if nothing was due.
    pub async fn keep_alive(&self) -> anyhow::Result<Option<i64>> {
        let Some(s) = self.session.locked().clone() else { return Ok(None) };
        let soon = now() + 45 * 60;
        let refresh_due = s.refresh_expires_at_unix != 0 && s.refresh_expires_at_unix < now() + 3 * 3600;
        if s.expires_at_unix > soon && !refresh_due {
            return Ok(None);
        }
        let fresh = self.renew(&s).await?;
        Ok(Some(fresh.refresh_expires_at_unix))
    }

    /// Swaps the refresh token in `stale` for a new session. If another
    /// renewal finished while this one waited, its result is used instead of
    /// spending the (now replaced) token again.
    async fn renew(&self, stale: &Session) -> anyhow::Result<Session> {
        let _turn = self.renewing.lock().await;
        let current = self.session.locked().clone();
        match current {
            Some(c) if c.refresh_token != stale.refresh_token => return Ok(c),
            None => bail!("Not signed in to Epic"),
            _ => {}
        }
        let fresh = self.token(&[("grant_type", "refresh_token"), ("refresh_token", &stale.refresh_token)]).await?;
        // Signed out (or in again) while Epic answered: a sign-out must stay one.
        let mut current = self.session.locked();
        if current.as_ref().is_none_or(|c| c.refresh_token != stale.refresh_token) {
            bail!("Not signed in to Epic");
        }
        (self.on_session)(Some(&fresh));
        *current = Some(fresh.clone());
        Ok(fresh)
    }

    /// A valid access token, refreshing it when it is about to expire.
    async fn access(&self) -> anyhow::Result<Option<Session>> {
        let Some(s) = self.session.locked().clone() else { return Ok(None) };
        if s.expires_at_unix - now() > 120 {
            return Ok(Some(s));
        }
        // A rejected refresh means the refresh token itself expired:
        // report SESSION_EXPIRED so the app can sign in again
        // silently. Anything else (offline, Epic down) keeps the session.
        Ok(Some(self.renew(&s).await?))
    }

    async fn get<T: serde::de::DeserializeOwned>(&self, url: &str, s: &Session) -> anyhow::Result<T> {
        let mut res = self.http.get(url).bearer_auth(&s.access_token).send().await?;
        // Epic can drop an access token before its stated expiry: renew once
        // and retry. A rejected renewal is SESSION_EXPIRED from `token`.
        if res.status().as_u16() == 401 {
            let fresh = self.renew(s).await?;
            res = self.http.get(url).bearer_auth(&fresh.access_token).send().await?;
        }
        // Still refused with a fresh token: start the silent re-sign-in.
        if res.status().as_u16() == 401 {
            bail!(SESSION_EXPIRED);
        }
        if !res.status().is_success() {
            bail!("Epic returned {} for {}", res.status(), url.split('?').next().unwrap_or(url));
        }
        Ok(res.json().await?)
    }

    async fn library_records(&self, s: &Session) -> anyhow::Result<Vec<LibraryRecord>> {
        // Far more pages than any library has; a cursor Epic keeps repeating
        // would otherwise loop forever.
        const MAX_PAGES: usize = 200;
        let mut out = Vec::new();
        let mut url = LIBRARY_URL.to_string();
        let mut seen = std::collections::HashSet::new();
        for _ in 0..MAX_PAGES {
            let page: LibraryPage = self.get(&url, s).await?;
            out.extend(page.records);
            match page.response_metadata.and_then(|m| m.next_cursor) {
                Some(c) if !c.is_empty() && seen.insert(c.clone()) => url = format!("{LIBRARY_URL}&cursor={}", encode(&c)),
                _ => break,
            }
        }
        Ok(out)
    }

    async fn playtime(&self, s: &Session) -> anyhow::Result<HashMap<String, i64>> {
        let items: Vec<PlaytimeItem> = self.get(&format!("{PLAYTIME_URL}/{}/all", s.account_id), s).await?;
        Ok(items.into_iter().map(|p| (p.artifact_id, p.total_time)).collect())
    }

    async fn fetch_catalog(&self, s: &Session, id: &EpicId) -> Option<(String, CatalogEntry)> {
        let url = format!(
            "{CATALOG_URL}/{}/bulk/items?id={}&country=US&locale=en-US&includeMainGameDetails=true",
            id.namespace, id.catalog_item_id
        );
        let items: HashMap<String, CatalogItem> = self.get(&url, s).await.ok()?;
        let item = items.get(&id.catalog_item_id)?;
        Some((id.catalog_item_id.clone(), catalog_entry(item)))
    }

    /// Fetch catalog details for items we haven't seen, 8 at a time, and cache them.
    async fn fill_catalog(&self, s: &Session, ids: &[EpicId]) {
        let missing: Vec<&EpicId> = {
            let cat = self.catalog.locked();
            ids.iter().filter(|i| !cat.get(&i.catalog_item_id).is_some_and(|c| c.described)).collect()
        };
        if missing.is_empty() {
            return;
        }
        // Batches of 8 in flight; join_all keeps the futures free of closure
        // lifetimes, which async_trait's Send bound can't see through.
        let mut fetched = Vec::new();
        for chunk in missing.chunks(8) {
            let batch = futures::future::join_all(chunk.iter().map(|id| self.fetch_catalog(s, id))).await;
            fetched.extend(batch.into_iter().flatten());
        }
        // Offline or Epic down: nothing learned, so leave the file alone.
        if fetched.is_empty() {
            return;
        }
        let mut cat = self.catalog.locked();
        cat.extend(fetched);
        if let Ok(json) = serde_json::to_string(&*cat) {
            let _ = std::fs::write(&self.catalog_cache, json);
        }
    }
}

#[async_trait]
impl LibraryProvider for Epic {
    fn id(&self) -> StoreId {
        StoreId::Epic
    }

    async fn installed(&self) -> anyhow::Result<Vec<GameEntry>> {
        let played = self.last_played();
        let riot = riot_metadata();
        // The old launcher's records, then the new launcher's list, which
        // wins for a game in both.
        let mut by_id: HashMap<String, GameEntry> =
            read_manifests(&self.manifests, &riot).into_iter().map(|g| (g.store_game_id.clone(), g)).collect();
        if let Some(dir) = &self.eglv2 {
            if let Ok(text) = std::fs::read_to_string(dir.join("installations.jsonl")) {
                // Names: Epic's catalogue, else the old records the new
                // launcher kept when it took over.
                let old = read_manifests(&dir.join("import-scan").join("v1-items"), &riot);
                let cat = self.catalog.locked();
                let known = |id: &EpicId| -> Known {
                    match cat.get(&id.catalog_item_id) {
                        Some(c) if !c.is_game => Known::NotAGame,
                        Some(c) => Known::Title(c.title.clone()),
                        None => old.iter().find(|g| g.store_game_id == id.encode()).map_or(Known::Unknown, |g| Known::Title(g.title.clone())),
                    }
                };
                for g in parse_installations(&text, &riot, known) {
                    by_id.insert(g.store_game_id.clone(), g);
                }
            }
        }
        Ok(by_id
            .into_values()
            .map(|mut g| {
                g.store_last_played = played.get(&g.store_game_id).copied();
                g
            })
            .collect())
    }

    async fn owned(&self) -> anyhow::Result<Vec<GameEntry>> {
        let Some(s) = self.access().await? else { return Ok(Vec::new()) };
        let records = self.library_records(&s).await.context("reading your Epic library")?;
        let ids: Vec<EpicId> = records
            .into_iter()
            // "ue" is Unreal Engine marketplace content, not games.
            .filter(|r| r.namespace != "ue" && r.sandbox_type.as_deref() != Some("PRIVATE"))
            .map(|r| EpicId { namespace: r.namespace, catalog_item_id: r.catalog_item_id, app_name: r.app_name })
            .collect();
        self.fill_catalog(&s, &ids).await;
        let playtime = self.playtime(&s).await.unwrap_or_default();
        let played = self.last_played();

        let cat = self.catalog.locked();
        Ok(ids
            .into_iter()
            .filter_map(|id| {
                let c = cat.get(&id.catalog_item_id)?;
                c.is_game.then(|| GameEntry {
                    store: StoreId::Epic,
                    store_game_id: id.encode(),
                    title: c.title.clone(),
                    installed: false,
                    install_dir: None,
                    store_playtime_secs: playtime.get(&id.app_name).copied(),
                    store_last_played: played.get(&id.encode()).copied(),
                })
            })
            .collect())
    }

    fn artwork(&self, store_game_id: &str) -> Artwork {
        let Some(id) = EpicId::decode(store_game_id) else { return Artwork::default() };
        let cat = self.catalog.locked();
        cat.get(&id.catalog_item_id)
            .map(|c| Artwork { cover: c.cover.clone(), hero: c.hero.clone(), logo: c.logo.clone() })
            .unwrap_or_default()
    }

    fn description(&self, store_game_id: &str) -> Option<String> {
        let id = EpicId::decode(store_game_id)?;
        self.catalog.locked().get(&id.catalog_item_id)?.description.clone()
    }

    fn launch(&self, store_game_id: &str) -> LaunchAction {
        let uri = EpicId::decode(store_game_id)
            .map(|id| id.launcher_uri("launch"))
            .unwrap_or_else(|| "com.epicgames.launcher://store".into());
        LaunchAction::Uri { uri }
    }

    fn install(&self, store_game_id: &str) -> Option<LaunchAction> {
        EpicId::decode(store_game_id).map(|id| LaunchAction::Uri { uri: id.launcher_uri("install") })
    }
}

/// Percent-encodes a query value (Epic's cursors are base64, with `+/=`).
fn encode(s: &str) -> String {
    s.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => (b as char).to_string(),
            _ => format!("%{b:02X}"),
        })
        .collect()
}

fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Manifest {
    display_name: String,
    app_name: String,
    catalog_namespace: String,
    catalog_item_id: String,
    install_location: Option<String>,
    #[serde(default)]
    b_is_incomplete_install: bool,
    #[serde(default)]
    app_categories: Vec<String>,
    #[serde(default)]
    main_game_app_name: String,
    #[serde(default)]
    launch_command: String,
}

/// Riot's own record of its games, where it says the game really is.
fn riot_metadata() -> PathBuf {
    let data = std::env::var_os("ProgramData").map(PathBuf::from).unwrap_or_else(|| PathBuf::from(r"C:\ProgramData"));
    data.join("Riot Games").join("Metadata")
}

/// Riot games on Epic (Valorant, League) get only a small Live.exe in
/// Epic's folder, which hands over to the Riot Client; the game itself is
/// wherever Riot installed it. Its product_settings.yaml says where.
/// RiotClientInstalls.json is not used: it keeps old folders long after.
fn riot_install(launch_command: &str, metadata: &Path) -> Option<String> {
    let arg = |name: &str| {
        launch_command.split_whitespace().find_map(|a| a.strip_prefix(name)).filter(|v| !v.is_empty() && !v.contains(['/', '\\', '.']))
    };
    let product = format!("{}.{}", arg("--launch-product=")?, arg("--launch-patchline=").unwrap_or("live"));
    let yaml = std::fs::read_to_string(metadata.join(&product).join(format!("{product}.product_settings.yaml"))).ok()?;
    let path = yaml.lines().find_map(|l| l.trim().strip_prefix("product_install_full_path:"))?.trim().trim_matches('"');
    Path::new(path).is_dir().then(|| path.replace('/', "\\"))
}

fn parse_manifest(text: &str, riot: &Path) -> Option<GameEntry> {
    let m: Manifest = serde_json::from_str(text).ok()?;
    // DLC manifests point at their main game; plugins and tools aren't "games".
    let is_dlc = !m.main_game_app_name.is_empty() && m.main_game_app_name != m.app_name;
    if is_dlc || !m.app_categories.iter().any(|c| c == "games") {
        return None;
    }
    let id = EpicId { namespace: m.catalog_namespace, catalog_item_id: m.catalog_item_id, app_name: m.app_name };
    Some(GameEntry {
        store: StoreId::Epic,
        store_game_id: id.encode(),
        title: m.display_name,
        installed: !m.b_is_incomplete_install,
        install_dir: riot_install(&m.launch_command, riot).or(m.install_location),
        store_playtime_secs: None,
        store_last_played: None,
    })
}

/// Every game among the old launcher's .item records in `dir`.
fn read_manifests(dir: &Path, riot: &Path) -> Vec<GameEntry> {
    let Ok(read) = std::fs::read_dir(dir) else { return Vec::new() };
    read.flatten()
        .filter(|f| f.path().extension().is_some_and(|e| e == "item"))
        .filter_map(|f| std::fs::read_to_string(f.path()).ok())
        .filter_map(|t| parse_manifest(&t, riot))
        .collect()
}

/// One line of the new launcher's installations.jsonl. The first line is a
/// header without these fields, and is skipped.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Installation {
    complete: bool,
    dir: String,
    namespace: String,
    item_id: String,
    /// The app name in the old records ("Heather" for RDR2).
    artifact_id: String,
    #[serde(default)]
    launch_command: String,
}

/// What Hearth knows about an installed game the new list doesn't name.
enum Known {
    Title(String),
    /// DLC, a tool or an add-on: not shown as a game.
    NotAGame,
    Unknown,
}

/// The new launcher's install list. It names no games, so `known` gives
/// each one's title; failing that, its folder's name is made readable.
fn parse_installations(text: &str, riot: &Path, known: impl Fn(&EpicId) -> Known) -> Vec<GameEntry> {
    text.lines()
        .filter_map(|l| serde_json::from_str::<Installation>(l).ok())
        .filter_map(|i| {
            let id = EpicId { namespace: i.namespace, catalog_item_id: i.item_id, app_name: i.artifact_id };
            let title = match known(&id) {
                Known::NotAGame => return None,
                Known::Title(t) => t,
                Known::Unknown => title_from_folder(&i.dir)?,
            };
            Some(GameEntry {
                store: StoreId::Epic,
                store_game_id: id.encode(),
                title,
                installed: i.complete,
                install_dir: riot_install(&i.launch_command, riot).or(Some(i.dir)),
                store_playtime_secs: None,
                store_last_played: None,
            })
        })
        .collect()
}

/// "RedDeadRedemption2" → "Red Dead Redemption 2", "Hogwarts_Legacy" →
/// "Hogwarts Legacy": the last resort for a game nothing else names.
fn title_from_folder(dir: &str) -> Option<String> {
    let name = dir.trim_end_matches(['\\', '/']).rsplit(['\\', '/']).next()?;
    let mut out = String::new();
    let mut prev: Option<char> = None;
    for c in name.chars() {
        let c = if c == '_' || c == '-' { ' ' } else { c };
        if let Some(p) = prev {
            let word_starts = (p.is_lowercase() && c.is_uppercase())
                || (p.is_alphabetic() && c.is_ascii_digit())
                || (p.is_ascii_digit() && c.is_alphabetic());
            if word_starts && p != ' ' && c != ' ' {
                out.push(' ');
            }
        }
        out.push(c);
        prev = Some(c);
    }
    let out = out.split_whitespace().collect::<Vec<_>>().join(" ");
    (!out.is_empty()).then_some(out)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct LibraryPage {
    #[serde(default)]
    records: Vec<LibraryRecord>,
    response_metadata: Option<ResponseMetadata>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ResponseMetadata {
    next_cursor: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct LibraryRecord {
    namespace: String,
    catalog_item_id: String,
    app_name: String,
    sandbox_type: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PlaytimeItem {
    artifact_id: String,
    total_time: i64,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct CatalogItem {
    title: String,
    #[serde(default)]
    description: Option<String>,
    #[serde(default)]
    key_images: Vec<KeyImage>,
    #[serde(default)]
    categories: Vec<Category>,
    main_game_item: Option<serde_json::Value>,
}

#[derive(Deserialize)]
struct KeyImage {
    #[serde(rename = "type")]
    kind: String,
    url: String,
}

#[derive(Deserialize)]
struct Category {
    path: String,
}

fn catalog_entry(item: &CatalogItem) -> CatalogEntry {
    let img = |kinds: &[&str]| {
        kinds
            .iter()
            .find_map(|k| item.key_images.iter().find(|i| i.kind == *k))
            .map(|i| i.url.clone())
    };
    let is_game = item.main_game_item.is_none()
        && item.categories.iter().any(|c| c.path == "games")
        && !item.categories.iter().any(|c| c.path == "addons" || c.path == "digitalextras");
    CatalogEntry {
        title: item.title.clone(),
        is_game,
        cover: img(&["DieselGameBoxTall", "OfferImageTall", "Thumbnail"]),
        hero: img(&["DieselGameBox", "OfferImageWide", "DieselStoreFrontWide"]),
        logo: img(&["DieselGameBoxLogo"]),
        description: item.description.as_deref().map(crate::metadata::plain_text).filter(|d| !d.is_empty()),
        described: true,
    }
}

/// Fails loudly if a code was pasted with the surrounding JSON by mistake.
pub fn clean_code(input: &str) -> anyhow::Result<String> {
    if let Some(c) = code_from_redirect_body(input) {
        return Ok(c);
    }
    let c = input.trim().trim_matches('"');
    if c.len() < 16 || !c.chars().all(|ch| ch.is_ascii_alphanumeric()) {
        return Err(anyhow!("That doesn't look like an Epic authorization code"));
    }
    Ok(c.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    const MANIFEST: &str = r#"{
        "FormatVersion": 0, "bIsIncompleteInstall": false,
        "DisplayName": "Red Dead Redemption 2", "AppName": "Heather",
        "CatalogNamespace": "b30b6d1b4dfd4dcc93b5490be5e094e5",
        "CatalogItemId": "22a7b503221442daa2fb16ad37b6ccbf",
        "InstallLocation": "D:\\Games\\Epic Games\\RedDeadRedemption2",
        "AppCategories": ["public", "games", "applications"], "MainGameAppName": ""
    }"#;

    #[test]
    fn parses_installed_manifest_and_launch_uri() {
        let g = parse_manifest(MANIFEST, Path::new("nowhere")).unwrap();
        assert_eq!(g.title, "Red Dead Redemption 2");
        assert!(g.installed);
        assert_eq!(g.install_dir.as_deref(), Some(r"D:\Games\Epic Games\RedDeadRedemption2"));
        let id = EpicId::decode(&g.store_game_id).unwrap();
        assert_eq!(id.app_name, "Heather");
        assert_eq!(
            id.launcher_uri("launch"),
            "com.epicgames.launcher://apps/b30b6d1b4dfd4dcc93b5490be5e094e5%3A22a7b503221442daa2fb16ad37b6ccbf%3AHeather?action=launch&silent=true"
        );
    }

    #[test]
    fn riot_games_live_where_riot_put_them() {
        let meta = std::env::temp_dir().join(format!("hearth-riot-{}", std::process::id()));
        let game = meta.join("VALORANT").join("live");
        std::fs::create_dir_all(meta.join("valorant.live")).unwrap();
        std::fs::create_dir_all(&game).unwrap();
        let yaml = format!(
            "patching_policy: \"manual\"\nproduct_install_full_path: \"{}\"\nproduct_install_root: \"x\"\n",
            game.to_string_lossy().replace('\\', "/")
        );
        std::fs::write(meta.join("valorant.live").join("valorant.live.product_settings.yaml"), yaml).unwrap();
        // As Epic writes it: its own folder holds only Live.exe.
        let valorant = r#"{"DisplayName": "VALORANT", "AppName": "602eb4abc8764c87b7f2607a1ef8c18e",
            "CatalogNamespace": "ns", "CatalogItemId": "cat",
            "InstallLocation": "D:\\Games\\Epic Games\\VALORANT", "LaunchExecutable": "Live.exe",
            "LaunchCommand": "--launch-product=valorant --launch-patchline=live --thirdparty",
            "AppCategories": ["games", "applications"]}"#;
        let dir = parse_manifest(valorant, &meta).unwrap().install_dir;
        // Riot's record gone or pointing nowhere: Epic's folder, as before.
        let fallback = parse_manifest(valorant, Path::new("nowhere")).unwrap().install_dir;
        let escape = parse_manifest(&valorant.replace("valorant --", "../valorant --"), &meta).unwrap().install_dir;
        let _ = std::fs::remove_dir_all(&meta);
        assert_eq!(dir.as_deref(), Some(game.to_string_lossy().as_ref()));
        assert_eq!(fallback.as_deref(), Some(r"D:\Games\Epic Games\VALORANT"));
        assert_eq!(escape, fallback);
        // Not a Riot game: untouched.
        assert_eq!(parse_manifest(MANIFEST, &meta).unwrap().install_dir.as_deref(), Some(r"D:\Games\Epic Games\RedDeadRedemption2"));
    }

    /// As the new launcher wrote it on the user's PC (December 2026).
    const INSTALLATIONS: &str = r#"{"version":1,"writtenAt":"2026-12-07T21:34:48Z","entries":2}
{"installationId":"3D9E","complete":true,"dir":"D:\\Games\\Epic Games\\RedDeadRedemption2","platform":"Windows","namespace":"b30b6d1b4dfd4dcc93b5490be5e094e5","itemId":"22a7b503221442daa2fb16ad37b6ccbf","artifactId":"Heather","version":"1","launchCommand":"","launchExecutable":"PlayRDR2.exe"}
{"installationId":"C532","complete":false,"dir":"D:\\Games\\Epic Games\\VALORANT","platform":"Windows","namespace":"cbd5","itemId":"d1ae","artifactId":"602eb4abc8764c87b7f2607a1ef8c18e","version":"1","launchCommand":"--launch-product=valorant --launch-patchline=live --thirdparty","launchExecutable":"Live.exe"}"#;

    #[test]
    fn reads_the_new_launchers_install_list() {
        let games = parse_installations(INSTALLATIONS, Path::new("nowhere"), |id| {
            if id.app_name == "Heather" { Known::Title("Red Dead Redemption 2".into()) } else { Known::Unknown }
        });
        assert_eq!(games.len(), 2);
        // Same id as the old records, so the library keeps the game's history.
        assert_eq!(games[0].store_game_id, parse_manifest(MANIFEST, Path::new("nowhere")).unwrap().store_game_id);
        assert_eq!(games[0].title, "Red Dead Redemption 2");
        assert!(games[0].installed);
        assert_eq!(games[0].install_dir.as_deref(), Some(r"D:\Games\Epic Games\RedDeadRedemption2"));
        // Nothing names it: the folder does, readably. Half-installed: not installed.
        assert_eq!(games[1].title, "VALORANT");
        assert!(!games[1].installed);
        // Add-ons are left out.
        assert!(parse_installations(INSTALLATIONS, Path::new("nowhere"), |_| Known::NotAGame).is_empty());
    }

    #[test]
    fn folder_names_become_readable_titles() {
        assert_eq!(title_from_folder(r"D:\Games\Epic Games\RedDeadRedemption2").as_deref(), Some("Red Dead Redemption 2"));
        assert_eq!(title_from_folder(r"D:\Games\Hogwarts_Legacy\").as_deref(), Some("Hogwarts Legacy"));
        assert_eq!(title_from_folder(r"D:\Games\VALORANT").as_deref(), Some("VALORANT"));
        assert_eq!(title_from_folder(r"D:\Games\Cyberpunk 2077").as_deref(), Some("Cyberpunk 2077"));
        assert_eq!(title_from_folder(""), None);
    }

    #[test]
    fn skips_dlc_and_non_games() {
        let dlc = MANIFEST.replace(r#""MainGameAppName": """#, r#""MainGameAppName": "Other""#);
        assert!(parse_manifest(&dlc, Path::new("nowhere")).is_none());
        let tool = MANIFEST.replace(r#""public", "games", "applications""#, r#""public", "applications""#);
        assert!(parse_manifest(&tool, Path::new("nowhere")).is_none());
    }

    #[test]
    fn reads_library_page_and_playtime() {
        let page: LibraryPage = serde_json::from_str(
            r#"{"responseMetadata":{"nextCursor":"abc"},"records":[
                {"namespace":"ns","catalogItemId":"cat","appName":"app","sandboxType":"PUBLIC","productId":"p"}]}"#,
        )
        .unwrap();
        assert_eq!(page.records[0].app_name, "app");
        assert_eq!(page.response_metadata.unwrap().next_cursor.as_deref(), Some("abc"));

        let pt: Vec<PlaytimeItem> =
            serde_json::from_str(r#"[{"accountId":"a","artifactId":"Heather","totalTime":46080}]"#).unwrap();
        assert_eq!((pt[0].artifact_id.as_str(), pt[0].total_time), ("Heather", 46080));
    }

    #[test]
    fn catalog_picks_art_and_rejects_addons() {
        let item: CatalogItem = serde_json::from_str(
            r#"{"title":"Celeste","keyImages":[
                {"type":"DieselGameBox","url":"wide.jpg"},{"type":"DieselGameBoxTall","url":"tall.jpg"},
                {"type":"DieselGameBoxLogo","url":"logo.png"}],
               "categories":[{"path":"games"},{"path":"applications"}]}"#,
        )
        .unwrap();
        let c = catalog_entry(&item);
        assert!(c.is_game);
        assert_eq!((c.cover.as_deref(), c.hero.as_deref(), c.logo.as_deref()), (Some("tall.jpg"), Some("wide.jpg"), Some("logo.png")));

        let dlc: CatalogItem = serde_json::from_str(
            r#"{"title":"Soundtrack","categories":[{"path":"addons"}],"mainGameItem":{"id":"x"}}"#,
        )
        .unwrap();
        assert!(!catalog_entry(&dlc).is_game);
    }

    #[test]
    fn extracts_code_from_redirect_json_or_plain_paste() {
        let body = r#"{"warning":"Do not share this code","redirectUrl":"x","authorizationCode":"0123456789abcdef0123456789abcdef","sid":null}"#;
        assert_eq!(code_from_redirect_body(body).as_deref(), Some("0123456789abcdef0123456789abcdef"));
        assert_eq!(clean_code(body).unwrap(), "0123456789abcdef0123456789abcdef");
        assert_eq!(clean_code(" \"0123456789abcdef0123456789abcdef\" ").unwrap(), "0123456789abcdef0123456789abcdef");
        assert!(clean_code("hello").is_err());
    }

    #[test]
    fn login_url_wraps_the_redirect() {
        let u = login_url();
        assert!(u.starts_with("https://www.epicgames.com/id/login?redirectUrl=https%3A%2F%2Fwww.epicgames.com%2Fid%2Fapi%2Fredirect%3FclientId%3D"));
        assert!(u.ends_with("%26responseType%3Dcode"));
    }
}
