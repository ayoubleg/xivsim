//! Pack loading (native: the folder and its base; web: `xivsim_pack::remote` over HTTP) and the static data the client
//! reads from its own copy of the pack: waymarks, theme colours, NPC definitions, labels.

use xivsim_pack::Pack;
use xivsim_sim_core::{ChoiceSetting, RunMode, Vec2 as GVec2};
use xivsim_session::RunRequest;

use super::args::{GameArgs, Select};

/// Whether the packs mounted so far are public archives only (no game files inside): the home board then asks for the game
/// folder (`ui::gamefiles`). A pack folder, or a full archive, counts as having game files.
#[cfg(not(target_arch = "wasm32"))]
static SEEN_PUBLIC: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
#[cfg(not(target_arch = "wasm32"))]
static SEEN_FULL: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

#[cfg(not(target_arch = "wasm32"))]
pub fn only_public_packs() -> bool {
    use std::sync::atomic::Ordering::Relaxed;
    SEEN_PUBLIC.load(Relaxed) && !SEEN_FULL.load(Relaxed)
}

#[cfg(not(target_arch = "wasm32"))]
fn note_kind(loc: &str) {
    use std::sync::atomic::Ordering::Relaxed;
    let public = xivsim_pack::xpk::is_xpk_location(loc) && xivsim_pack::xpk::open_cached(loc).is_ok_and(|a| a.meta.public);
    (if public { &SEEN_PUBLIC } else { &SEEN_FULL }).store(true, Relaxed);
}

/// Mounts the pack synchronously (native): a pack folder (and its base folder), or an `.xpk` archive (both layers inside).
#[cfg(not(target_arch = "wasm32"))]
pub fn load_native(dir: &str) -> Result<Pack, String> {
    let resolved = resolve_native(dir);
    let dir = resolved.as_str();
    let r = if xivsim_pack::xpk::is_xpk_location(dir) { xivsim_pack::xpk::mount_xpk(dir) } else { xivsim_pack::mount_dir(dir) };
    let pack = r.map_err(|d| d.iter().map(|x| x.to_string()).collect::<Vec<_>>().join("\n"))?;
    note_kind(dir);
    // said once per pack location: the home screen mounts every pack it lists
    static SAID: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());
    let mut said = SAID.lock().unwrap_or_else(|e| e.into_inner());
    if !said.iter().any(|s| s == dir) {
        said.push(dir.to_string());
        match game_files_notice(dir, &pack) {
            Some(Err(e)) => bevy::log::error!("{dir}: {e}"),
            Some(Ok(w)) => bevy::log::warn!("{dir}: {w}"),
            None => {}
        }
    }
    Ok(pack)
}

/// State of the game files of a public pack (docs/tech/extract.md): `Err` = none were extracted next to it (the text
/// names the command to run; the fight plays without game art), `Ok` = a warning (extracted for another version of
/// the pack, files missing from the game or different from the pack's reference), `None` = nothing to say. The game
/// files written by `xivsim-extract` in `extracted/` next to the pack are read without any option: they are layer
/// roots (`xivsim_pack::xpk::layer_roots`).
#[cfg(not(target_arch = "wasm32"))]
pub fn game_files_notice(loc: &str, pack: &Pack) -> Option<Result<String, String>> {
    // the installation answers for the game files the pack lacks (`--game-fallback`): nothing to tell
    if xivsim_pack::fallback::active() {
        return None;
    }
    xivsim_pack::xpk::extract_notice(loc, pack.base_id.as_deref())
}

/// Native lookup order shared by the board, direct launches and announced fight changes.
/// Folder names are pack ids (P002). Prefer complete archives to public ones of the same id,
/// keeping directory order and filename order for ties. Never mount every fight just to resolve an id.
#[cfg(not(target_arch = "wasm32"))]
fn native_locations(root: &str, exe: Option<&std::path::Path>) -> Vec<(String, String)> {
    let mut out = Vec::new();
    if let Ok(rd) = std::fs::read_dir(root) {
        for entry in rd.flatten() {
            let id = entry.file_name().to_string_lossy().into_owned();
            if id == "common" || id.starts_with("chara_") || !entry.path().join("pack.toml").is_file()
                || xivsim_pack::audio::is_audio_dir(entry.path())
            {
                continue;
            }
            out.push((id.clone(), format!("{root}/{id}")));
        }
        out.sort();
    }
    let root = std::path::Path::new(root);
    let mut archives = xivsim_pack::xpk::discover(root);
    if let Some(dir) = exe.filter(|d| *d != root) {
        archives.extend(xivsim_pack::xpk::discover(dir));
    }
    let disk = archives.into_iter().map(|(p, m)| (m.id, p.to_string_lossy().replace('\\', "/"), m.public));
    merge_locations(out, disk, super::embedded::locations())
}

#[cfg(not(target_arch = "wasm32"))]
fn merge_locations(
    mut folders: Vec<(String, String)>,
    archives: impl Iterator<Item = (String, String, bool)>,
    embedded: Vec<(String, String)>,
) -> Vec<(String, String)> {
    let mut archives: Vec<_> = archives.collect();
    archives.sort_by_key(|(_, _, public)| *public);
    for (id, loc) in archives.into_iter().map(|(id, loc, _)| (id, loc)).chain(embedded) {
        if id != "common" && !id.starts_with("chara_") && !folders.iter().any(|(i, _)| i == &id) {
            folders.push((id, loc));
        }
    }
    folders
}

#[cfg(not(target_arch = "wasm32"))]
fn locations(root: &str) -> Vec<(String, String)> {
    let exe = std::env::current_exe().ok();
    native_locations(root, exe.as_deref().and_then(std::path::Path::parent))
}

/// Keep an explicit disk path as supplied. Resolve aliases before creating Opts, so logic, audio
/// and graphics all use the same physical or virtual layer roots.
#[cfg(not(target_arch = "wasm32"))]
pub fn resolve_native(dir: &str) -> String {
    let explicit = super::args::raw_args().windows(2).any(|a| a[0] == "--pack" && a[1] == dir);
    resolve_from(dir, explicit, || locations(&crate::ui::home::pack_root()))
}

#[cfg(not(target_arch = "wasm32"))]
fn resolve_from(dir: &str, explicit: bool, lookup: impl FnOnce() -> Vec<(String, String)>) -> String {
    let Some(id) = super::embedded::missing_id(dir) else { return dir.to_string() };
    if dir == super::embedded::location(&id) {
        // Already selected by discovery. Register its bytes also on a direct launch.
        let _ = super::embedded::locations();
        return dir.to_string();
    }
    // A named file or custom directory on the command line should report its own load error.
    // Automatically generated siblings, on the other hand, can have a different format.
    let path = dir.replace('\\', "/");
    if explicit && path != format!("packs/{id}") && (path.contains('/') || xivsim_pack::xpk::is_xpk_location(dir)) {
        return dir.to_string();
    }
    lookup().into_iter().find(|(i, _)| i == &id).map(|(_, l)| l).unwrap_or_else(|| dir.to_string())
}

#[cfg(not(target_arch = "wasm32"))]
pub fn discover_native(root: &str) -> Vec<(String, Result<Pack, String>)> {
    locations(root).into_iter().map(|(_, loc)| {
        let pack = load_native(&loc);
        (loc, pack)
    }).collect()
}

/// `fetch` of a ranged request (`Range: bytes=a-b` or `bytes=-n`) of an `.xpk` over HTTP.
#[cfg(target_arch = "wasm32")]
pub struct WebRange;

#[cfg(target_arch = "wasm32")]
impl WebRange {
    /// Sends the request and returns the body and the `Content-Range` total. A 200 (the server ignored `Range`) is refused.
    async fn get(url: &str, range: String) -> Result<(Vec<u8>, Option<u64>), String> {
        let resp = super::webio::fetch(url, Some(&range)).await?;
        match resp.status() {
            206 => {}
            200 => return Err(format!("{url}: {}", xivsim_pack::xpk_remote::NO_RANGE)),
            s => return Err(format!("{url}: HTTP {s}")),
        }
        // "bytes 0-99/12345"
        let total = resp.headers().get("Content-Range").ok().flatten().and_then(|h| h.rsplit('/').next().and_then(|t| t.trim().parse::<u64>().ok()));
        let buf = wasm_bindgen_futures::JsFuture::from(resp.array_buffer().map_err(|e| format!("{url}: {e:?}"))?).await.map_err(|e| format!("{url}: {e:?}"))?;
        Ok((js_sys::Uint8Array::new(&buf).to_vec(), total))
    }
}

#[cfg(target_arch = "wasm32")]
impl xivsim_pack::xpk_remote::RangeFetch for WebRange {
    fn fetch_tail<'a>(&'a self, url: &'a str, n: u64) -> xivsim_pack::xpk_remote::Fut<'a, (Vec<u8>, u64)> {
        Box::pin(async move {
            let (b, total) = Self::get(url, format!("bytes=-{n}")).await?;
            let total = total.ok_or_else(|| format!("{url}: no readable Content-Range header (cross-origin server: expose Content-Range with Access-Control-Expose-Headers)"))?;
            Ok((b, total))
        })
    }
    fn fetch_range<'a>(&'a self, url: &'a str, start: u64, len: u64) -> xivsim_pack::xpk_remote::Fut<'a, Vec<u8>> {
        Box::pin(async move {
            let (b, _) = Self::get(url, format!("bytes={start}-{}", start + len - 1)).await?;
            if b.len() as u64 != len {
                return Err(format!("{url}: asked {len} bytes at {start}, got {}", b.len()));
            }
            Ok(b)
        })
    }
    fn slices(&self) -> bool {
        true
    }
    fn sleep_ms<'a>(&'a self, ms: u32) -> xivsim_pack::xpk_remote::Fut<'a, ()> {
        Box::pin(async move {
            super::webio::sleep_ms(ms).await;
            Ok(())
        })
    }
}

/// Browser fetch of a path relative to the page. A virtual path inside an `.xpk` opened by [`load_web`] is read from
/// the archive instead (merged `Range` requests).
#[cfg(target_arch = "wasm32")]
pub struct WebFetch;

#[cfg(target_arch = "wasm32")]
impl xivsim_pack::remote::Fetch for WebFetch {
    fn fetch<'a>(&'a self, path: &'a str) -> xivsim_pack::remote::FetchFuture<'a> {
        Box::pin(async move {
            if let Some(bytes) = super::webio::preferred_file(path).await {
                return Ok(bytes);
            }
            if let Some(r) = xivsim_pack::xpk_remote::read_virtual(path).await {
                return r?.ok_or_else(|| format!("{path}: HTTP 404"));
            }
            let resp = super::webio::fetch(path, None).await?;
            if !resp.ok() {
                return Err(format!("{path}: HTTP {}", resp.status()));
            }
            let buf = wasm_bindgen_futures::JsFuture::from(resp.array_buffer().map_err(|e| format!("{path}: {e:?}"))?)
                .await
                .map_err(|e| format!("{path}: {e:?}"))?;
            Ok(js_sys::Uint8Array::new(&buf).to_vec())
        })
    }
}

/// The fight packs served under `root` (`packs/index.json`, `{"format":1,"packs":["dsr","tea"]}`, written by
/// `xivsim-cli pack index`; the browser cannot list a folder). Without the index (missing, unreadable), `tea` alone.
#[cfg(target_arch = "wasm32")]
pub async fn web_pack_ids(root: &str) -> Vec<String> {
    let ids: Vec<String> = match xivsim_pack::remote::Fetch::fetch(&WebFetch, &format!("{root}/index.json")).await {
        Ok(b) => serde_json::from_slice::<serde_json::Value>(&b)
            .ok()
            .and_then(|v| v.get("packs").cloned())
            .and_then(|p| serde_json::from_value::<Vec<String>>(p).ok())
            .unwrap_or_default(),
        Err(_) => Vec::new(),
    };
    let ids: Vec<String> = ids.into_iter().filter(|i| i != "common" && !i.is_empty() && i.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')).collect();
    if ids.is_empty() {
        vec!["tea".into()]
    } else {
        ids
    }
}

/// The pack archives a site lists in its `/api/site` answer (`packs: [{ fight, public, url, .. }]`), one per fight, as
/// `(fight, url)` in the order the fights first appear: the full archive (`public: false`, game files inside) when the
/// fight has one, else the public one. Data decides, not the host: a public site lists only public archives and so gets
/// those. Entries without a fight or an address are skipped. Pure.
#[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
pub fn site_archives(doc: &serde_json::Value) -> Vec<(String, String)> {
    preferred_archives(doc, false)
}

fn preferred_archives(doc: &serde_json::Value, prefer_public: bool) -> Vec<(String, String)> {
    let mut out: Vec<(String, String, bool)> = Vec::new();
    for p in doc.get("packs").and_then(|p| p.as_array()).into_iter().flatten() {
        let (Some(fight), Some(url)) = (p.get("fight").and_then(|f| f.as_str()), p.get("url").and_then(|u| u.as_str())) else { continue };
        // the audio archive of a fight is not a fight (it is read by the sound, `site_audio_archive`)
        if is_audio_entry(p) {
            continue;
        }
        // nor is the character-files pack (`chara_8.0`): a download of the site, not a fight of the board
        if fight.starts_with("chara_") {
            continue;
        }
        if fight.is_empty() || url.is_empty() || !fight.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-') {
            continue;
        }
        let public = p.get("public").and_then(|v| v.as_bool()).unwrap_or(true);
        match out.iter_mut().find(|(f, _, _)| f == fight) {
            Some(e) if e.2 != prefer_public && public == prefer_public => *e = (fight.to_string(), url.to_string(), public),
            Some(_) => {}
            None => out.push((fight.to_string(), url.to_string(), public)),
        }
    }
    out.into_iter().map(|(f, u, _)| (f, u)).collect()
}

/// An entry of the site's `packs` list that is the audio archive of a fight (`audio: true`, or an archive named `<fight>-audio.xpk`).
#[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
fn is_audio_entry(p: &serde_json::Value) -> bool {
    p.get("audio").and_then(|a| a.as_bool()).unwrap_or(false) || p.get("name").and_then(|n| n.as_str()).is_some_and(|n| n.to_ascii_lowercase().ends_with("-audio.xpk"))
}

/// The address of the audio archive of `fight` in the site's `/api/site` answer: the entry marked as audio whose `fight` is the one
/// asked for, else `None` (the site has no sound for this fight: nothing is asked for). Pure.
#[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
pub fn site_audio_archive(doc: &serde_json::Value, fight: &str) -> Option<String> {
    doc.get("packs")?
        .as_array()?
        .iter()
        .filter(|p| is_audio_entry(p) && p.get("fight").and_then(|f| f.as_str()) == Some(fight))
        .find_map(|p| p.get("url").and_then(|u| u.as_str()).filter(|u| !u.is_empty()).map(str::to_string))
}

/// The audio archive that sits beside the combat archive `loc` (an address of `<id>.xpk`, a query is dropped): `<id>-audio.xpk` in the same
/// place. `None` for anything else (a folder, another file name: the public archive `<id>-public.xpk` has no sound). Pure.
#[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
pub fn sibling_audio_url(loc: &str, id: &str) -> Option<String> {
    let l = loc.split(['?', '#']).next().unwrap_or(loc);
    let (dir, file) = match l.rfind('/') {
        Some(i) => (&l[..=i], &l[i + 1..]),
        None => ("", l),
    };
    file.eq_ignore_ascii_case(&format!("{id}.xpk")).then(|| format!("{dir}{id}-audio.xpk"))
}

/// Where the audio archive of the fight at `loc` is (web). A combat archive served by the site (`/files/<name>`): the site's list
/// decides (a fight it lists no audio for has none, and no request is made for one). Any other address of an archive: the archive
/// beside it (`<id>-audio.xpk`), asked for as it is.
#[cfg(target_arch = "wasm32")]
pub async fn web_audio_url(loc: &str, id: &str) -> Option<String> {
    if loc.split(['?', '#']).next().is_some_and(|l| l.starts_with("/files/") || l.starts_with("../files/")) {
        if let Some(doc) = super::webio::site_pack_list().await {
            return site_audio_archive(&doc, id);
        }
    }
    sibling_audio_url(loc, id)
}

/// Where each fight of the home board is read from when the site lists its archives: the archive of each fight, except the
/// fight the page was opened on (`page` = its location and id), which keeps the page's archive. Pure.
#[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
pub fn site_locations(site: &[(String, String)], page: Option<(&str, &str)>) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    if let Some((loc, id)) = page {
        if !site.iter().any(|(f, _)| f == id) {
            out.push(loc.to_string());
        }
    }
    for (fight, url) in site {
        match page {
            Some((loc, pid)) if pid == fight => out.push(loc.to_string()),
            _ => out.push(url.clone()),
        }
    }
    out
}

/// The archives the hosting site serves (`/api/site`, same origin), `(fight, url)`; empty when the page has no such
/// answer (a plain static folder, a login page): the board then lists `packs/index.json`.
#[cfg(target_arch = "wasm32")]
pub async fn web_site_archives() -> Vec<(String, String)> {
    let Some(doc) = super::webio::site_pack_list().await else { return Vec::new() };
    let raw = super::args::raw_args();
    let full = raw.windows(2).any(|p| p[0] == "--packs" && p[1].eq_ignore_ascii_case("full"));
    if (super::webio::local_combat() && !full) || super::net::prefers_public(&raw) {
        preferred_archives(&doc, true)
    } else {
        site_archives(&doc)
    }
}

/// Where each fight of the home board is read from on the web: `root/<id>` (the public folders of `index.json`), except
/// the fight the page was opened on when that was an archive (`?pack=<url of a .xpk>`, its id `page.1`): that fight
/// keeps the archive (so keeps its game files) for every launch, the change of fight of a session included. An archive
/// whose id the index does not list comes first. Pure.
#[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
pub fn web_pack_locations(root: &str, ids: &[String], page: Option<(&str, &str)>) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    if let Some((loc, id)) = page {
        if !ids.iter().any(|i| i == id) {
            out.push(loc.to_string());
        }
    }
    for id in ids {
        match page {
            Some((loc, pid)) if pid == id => out.push(loc.to_string()),
            _ => out.push(format!("{root}/{id}")),
        }
    }
    out
}

/// The `?pack=` the page was opened with, when it is an archive.
#[cfg(target_arch = "wasm32")]
pub fn page_archive() -> Option<String> {
    archive_arg(&super::args::raw_args())
}

/// The value of `--pack` when it is an `.xpk` archive (an archive is read through its own directory, never through the
/// folder layout: no `manifest.json`, no `common/game/ui_index.toml` to ask for). A folder, or no `--pack`: `None`. Pure.
#[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
pub fn archive_arg(raw: &[String]) -> Option<String> {
    let i = raw.iter().position(|a| a == "--pack")?;
    raw.get(i + 1).filter(|p| xivsim_pack::xpk::is_xpk_location(p)).cloned()
}

/// Downloads and mounts the pack (web). An archive already opened by this page is not read again.
#[cfg(target_arch = "wasm32")]
pub async fn load_web(dir: String) -> Result<Pack, String> {
    if xivsim_pack::xpk::is_xpk_location(&dir) {
        // `?pack=<url of a .xpk>`: the directory, then the logic files in merged ranges; game files come later, on demand
        let a = match xivsim_pack::xpk_remote::registered(&dir) {
            Some(a) => a,
            None => {
                let a = xivsim_pack::xpk_remote::RemoteArchive::open(std::rc::Rc::new(WebRange), &dir).await?;
                xivsim_pack::xpk_remote::register(a.clone());
                a
            }
        };
        let pack = a.mount().await?;
        web_sys::console::log_1(&format!("XIVSIM_XPK {dir}: id {} {} entries, {} requests, {} bytes for the directory and the logic files", a.meta.id, a.dir.entries.len(), a.requests.get(), a.bytes.get()).into());
        return Ok(pack);
    }
    let d = xivsim_pack::remote::download_pack(&WebFetch, &dir).await?;
    d.mount().map_err(|d| d.iter().map(|x| x.to_string()).collect::<Vec<_>>().join("\n"))
}

/// `p1`, or `1` (game phase number, 1-based) to the phase id (same rule as `xivsim-cli run --phase`).
fn resolve_phase(pack: &Pack, arg: &str) -> Result<String, String> {
    if pack.phase(arg).is_some() {
        return Ok(arg.to_string());
    }
    if let Ok(n) = arg.parse::<usize>() {
        if let Some(p) = pack.phases.iter().find(|p| p.index as usize + 1 == n) {
            return Ok(p.id.clone());
        }
    }
    Err(format!("unknown phase {arg:?} (phases: {})", pack.phases.iter().map(|p| p.id.as_str()).collect::<Vec<_>>().join(", ")))
}

/// The run request of the command line (selection rules of `xivsim-cli run`, docs/tech/cli.md).
/// The pack options its `placeholders.toml` `[options]` turns on (or off) while the game files are missing (no
/// `game/index.toml`); empty with the game files. The board's option rows and the run request both start from these.
pub fn placeholder_options(pack: &Pack) -> Vec<(String, bool)> {
    if pack.file("game/index.toml").is_some() {
        return Vec::new();
    }
    let Some(f) = pack.file("placeholders.toml") else { return Vec::new() };
    let Ok(ph) = toml::from_str::<xivsim_pack::schema::PlaceholdersToml>(f.text()) else { return Vec::new() };
    ph.options.into_iter().filter(|(k, _)| pack.manifest.option.iter().any(|o| &o.id == k)).collect()
}

pub fn run_request(pack: &Pack, a: &GameArgs) -> Result<RunRequest, String> {
    let mode = if a.select == Select::FullPull {
        RunMode::FullPull
    } else {
        let pid = resolve_phase(pack, &a.phase)?;
        let ph = pack.phase(&pid).expect("resolved");
        match &a.select {
            Select::Mech(k) => {
                if !ph.mechanics.iter().any(|m| &m.key == k) {
                    return Err(format!("phase {pid} has no mechanic {k:?} (mechanics: {})", ph.mechanics.iter().map(|m| m.key.as_str()).collect::<Vec<_>>().join(", ")));
                }
                RunMode::Mechanic { phase: pid, mechanic: k.clone() }
            }
            Select::MechIndex(n) => match n.checked_sub(1).and_then(|i| ph.mechanics.get(i)) {
                Some(m) => RunMode::Mechanic { phase: pid, mechanic: m.key.clone() },
                None => return Err(format!("phase {pid} has {} mechanics, no number {n}", ph.mechanics.len())),
            },
            Select::Start(k) => {
                if !ph.starts.iter().any(|s| &s.key == k) {
                    return Err(format!("phase {pid} has no start point {k:?}"));
                }
                RunMode::Phase { phase: pid, start: k.clone() }
            }
            Select::Phase => match ph.starts.first() {
                Some(s) => RunMode::Phase { phase: pid, start: s.key.clone() },
                None => return Err(format!("phase {pid} has no start point")),
            },
            Select::FullPull => unreachable!(),
        }
    };
    let strat = a
        .strat
        .clone()
        .or_else(|| pack.manifest.pack.default_strat.clone())
        .or_else(|| pack.strats.keys().next().cloned())
        .unwrap_or_else(|| "lpdu".into());
    let mut req = RunRequest::new(pack.id(), mode, &strat);
    // the starting point chosen at launch of a full pull: the host seeks there at every start, Retry included (R38)
    if let (RunMode::FullPull, Some((n, key))) = (&req.mode, &a.at) {
        if let Some(ph) = pack.phases.iter().find(|p| p.index as usize == *n) {
            req.begin = Some((ph.id.clone(), key.clone()));
        }
    }
    for (k, v) in &a.choices {
        if !k.starts_with('_') {
            let Some(decl) = pack.choices.iter().find(|c| &c.key == k) else {
                return Err(format!("unknown choice {k:?}"));
            };
            if !decl.options.is_empty() && *v as usize >= decl.options.len() {
                return Err(format!("choice {k} has {} options, {v} is out of range", decl.options.len()));
            }
        }
        req.choices.insert(k.clone(), ChoiceSetting::Fixed(*v));
    }
    req.seed = Some(a.seed);
    req.focus = a.seat;
    req.immortal_players = a.immortal_players;
    req.immortal_bots = a.immortal_bots;
    // without the game files the pack may turn display aids on by default (`placeholders.toml` `[options]`): the aid stands in
    // for what the game's effects show. An option the caller set (command line, saved choice) is left as it is.
    for (k, on) in placeholder_options(pack) {
        if !a.options.iter().any(|(ak, _)| *ak == k) {
            req.options.insert(k, xivsim_sim_core::OptionValue::Bool(on));
        }
    }
    for (k, on) in &a.options {
        if !pack.manifest.option.iter().any(|o| &o.id == k) {
            return Err(format!("unknown pack option {k:?}"));
        }
        req.options.insert(k.clone(), xivsim_sim_core::OptionValue::Bool(*on));
    }
    if let Some(jobs) = pack.party_option(a.tanks.as_ref(), a.jobs.as_ref())? {
        req.options.insert(xivsim_pack::PARTY_JOBS.into(), jobs);
    }
    Ok(req)
}

/// One waymark of a preset: game label ("A".."D", "1".."4") and ground position.
#[derive(Clone, Debug, PartialEq)]
pub struct Waymark {
    /// Zero-based FieldMarker slot. Disabled markers leave holes in the preset.
    pub index: usize,
    pub label: &'static str,
    pub pos: GVec2,
}

/// Keys of the game's waymark preset JSON (03 §3.11). Each entry carries
/// `X`, `Y`, `Z`, `ID` and `Active`. The UI displays numeric markers as digits.
const WM_KEYS: [(&str, &str); 8] =
    [("A", "A"), ("B", "B"), ("C", "C"), ("D", "D"), ("One", "1"), ("Two", "2"), ("Three", "3"), ("Four", "4")];

/// `waymarks/<strat>.json` of the pack, if present. Inactive or malformed markers are skipped.
fn read_waymarks(pack: &Pack, strat: &str) -> Option<Vec<Waymark>> {
    let f = pack.file(&format!("waymarks/{strat}.json"))?;
    let v = serde_json::from_slice::<serde_json::Value>(&f.bytes).ok()?;
    v.as_object()?;
    let mut out = Vec::new();
    for (index, (key, label)) in WM_KEYS.into_iter().enumerate() {
        let m = &v[key];
        if m.get("Active").and_then(|a| a.as_bool()) == Some(false) {
            continue;
        }
        if let (Some(x), Some(z)) = (m["X"].as_f64(), m["Z"].as_f64()) {
            out.push(Waymark { index, label, pos: GVec2::new(x, z) });
        }
    }
    Some(out)
}

/// A preset applies from this phase until the next preset, including a direct
/// start at a later phase. An explicitly empty preset removes every marker.
pub fn phase_waymarks<'a>(pack: &Pack, strat: &str, phase_ids: impl Iterator<Item = &'a str>) -> Vec<std::sync::Arc<[Waymark]>> {
    use std::sync::Arc;

    let mut preset: Arc<[Waymark]> = read_waymarks(pack, strat).unwrap_or_default().into();
    phase_ids
        .map(|id| {
            if let Some(next) = read_waymarks(pack, &format!("{strat}_{id}")) {
                preset = next.into();
            }
            Arc::clone(&preset)
        })
        .collect()
}

/// Colour of a waymark: the game's marker colours (A and 1 red, B and 2 yellow, C and 3 blue, D and 4 purple), as in
/// the Waju waymark scene textures `wm_*` (assets/common/world_markers).
pub fn waymark_rgb(label: &str) -> [f32; 3] {
    match label {
        "A" | "1" => [0.95, 0.25, 0.25],
        "B" | "2" => [0.95, 0.85, 0.25],
        "C" | "3" => [0.3, 0.6, 1.0],
        _ => [0.75, 0.4, 0.95],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn native_lookup_resolves_aliases_and_generated_siblings_but_respects_explicit_paths() {
        let lookup = || vec![("fixture".to_string(), "disk/fixture.xpk".to_string())];
        assert_eq!(resolve_from("fixture", true, lookup), "disk/fixture.xpk");
        assert_eq!(resolve_from("packs/fixture", true, lookup), "disk/fixture.xpk");
        assert_eq!(resolve_from("embedded/fixture.xpk", false, lookup), "disk/fixture.xpk");
        for path in ["missing/fixture.xpk", "fixture.xpk", "custom/fixture", env!("CARGO_MANIFEST_DIR")] {
            assert_eq!(resolve_from(path, true, || panic!("unexpected lookup for {path}")), path);
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn native_folders_then_complete_archives_then_public_then_embedded() {
        let pair = |id: &str, path: &str| (id.to_string(), path.to_string());
        let archives = [
            ("tea", "packs/tea-public.xpk", true),
            ("tea", "packs/tea.xpk", false),
            ("tea", "bin/tea.xpk", false),
            ("dev", "bin/dev.xpk", false),
            ("dsr", "bin/dsr-public.xpk", true),
        ];
        let result = merge_locations(
            vec![pair("dev", "packs/dev")],
            archives.into_iter().map(|(id, path, public)| (id.to_string(), path.to_string(), public)),
            vec![pair("tea", "embedded/tea-public.xpk"), pair("dsr", "embedded/dsr-public.xpk"), pair("x", "embedded/x-public.xpk")],
        );
        assert_eq!(result, [
            pair("dev", "packs/dev"), pair("tea", "packs/tea.xpk"),
            pair("dsr", "bin/dsr-public.xpk"), pair("x", "embedded/x-public.xpk"),
        ]);
    }

    #[test]
    fn the_archive_the_page_was_opened_on_stays_the_location_of_its_fight() {
        let ids: Vec<String> = ["dsr", "tea"].iter().map(|s| s.to_string()).collect();
        assert_eq!(web_pack_locations("../packs", &ids, None), ["../packs/dsr", "../packs/tea"]);
        assert_eq!(web_pack_locations("../packs", &ids, Some(("/files/tea.xpk", "tea"))), ["../packs/dsr", "/files/tea.xpk"]);
        // an archive of a fight the index does not list is offered too, first
        assert_eq!(web_pack_locations("../packs", &ids, Some(("/files/x.xpk", "x"))), ["/files/x.xpk", "../packs/dsr", "../packs/tea"]);
    }

    #[test]
    fn an_archive_source_is_told_apart_from_a_folder() {
        let a = |s: &str| s.split(' ').map(str::to_string).collect::<Vec<_>>();
        assert_eq!(archive_arg(&a("xivsim --pack /files/tea.xpk --lang fr")).as_deref(), Some("/files/tea.xpk"));
        assert_eq!(archive_arg(&a("xivsim --pack /files/tea.XPK?v=3")).as_deref(), Some("/files/tea.XPK?v=3"));
        assert_eq!(archive_arg(&a("xivsim --pack ../packs/tea")), None);
        assert_eq!(archive_arg(&a("xivsim --lang fr")), None);
        assert_eq!(archive_arg(&a("xivsim --pack")), None);
    }

    #[test]
    fn the_site_list_gives_the_full_archive_of_each_fight_by_default() {
        let doc = serde_json::json!({ "packs": [
            { "name": "tea-public.xpk", "fight": "tea", "public": true, "url": "/files/tea-public.xpk" },
            { "name": "tea.xpk", "fight": "tea", "public": false, "url": "/files/tea.xpk" },
            { "name": "dsr-public.xpk", "fight": "dsr", "public": true, "url": "/files/dsr-public.xpk" },
            { "name": "bad", "fight": "../x", "public": false, "url": "/files/bad" },
            { "name": "chara_8.0.xpk", "fight": "chara_8.0", "public": false, "url": "/files/chara_8.0.xpk" },
        ] });
        let s = |a: &str, b: &str| (a.to_string(), b.to_string());
        assert_eq!(preferred_archives(&doc, true), [s("tea", "/files/tea-public.xpk"), s("dsr", "/files/dsr-public.xpk")]);
        let mut reversed = doc.clone();
        reversed["packs"].as_array_mut().unwrap().reverse();
        assert_eq!(preferred_archives(&reversed, true), [s("dsr", "/files/dsr-public.xpk"), s("tea", "/files/tea-public.xpk")]);
        // data decides: the fight with a full archive gets it, the one with only a public archive keeps that one
        assert_eq!(site_archives(&doc), [s("tea", "/files/tea.xpk"), s("dsr", "/files/dsr-public.xpk")]);
        let public_only = serde_json::json!({ "packs": [{ "fight": "tea", "public": true, "url": "/files/tea-public.xpk" }] });
        assert_eq!(site_archives(&public_only), [s("tea", "/files/tea-public.xpk")]);
        assert!(site_archives(&serde_json::json!({ "error": "x" })).is_empty());
        let site = site_archives(&doc);
        assert_eq!(site_locations(&site, None), ["/files/tea.xpk", "/files/dsr-public.xpk"]);
        assert_eq!(site_locations(&site, Some(("/files/tea-public.xpk", "tea"))), ["/files/tea-public.xpk", "/files/dsr-public.xpk"]);
    }

    #[test]
    fn the_audio_archive_of_a_fight_is_not_a_fight_and_is_found_by_the_site_list_or_beside_the_combat_archive() {
        let doc = serde_json::json!({ "packs": [
            { "name": "tea.xpk", "fight": "tea", "public": false, "url": "/files/tea.xpk" },
            { "name": "tea-audio.xpk", "fight": "tea", "public": false, "audio": true, "url": "/files/tea-audio.xpk" },
            { "name": "dsr-audio.xpk", "fight": "dsr", "public": false, "url": "/files/dsr-audio.xpk" },
            { "name": "dsr.xpk", "fight": "dsr", "public": false, "url": "/files/dsr.xpk" },
        ] });
        let s = |a: &str, b: &str| (a.to_string(), b.to_string());
        assert_eq!(site_archives(&doc), [s("tea", "/files/tea.xpk"), s("dsr", "/files/dsr.xpk")]);
        assert_eq!(site_audio_archive(&doc, "tea").as_deref(), Some("/files/tea-audio.xpk"));
        assert_eq!(site_audio_archive(&doc, "dsr").as_deref(), Some("/files/dsr-audio.xpk"), "an archive named <fight>-audio.xpk counts without the flag");
        assert_eq!(site_audio_archive(&doc, "x"), None);
        assert_eq!(site_audio_archive(&serde_json::json!({ "packs": [{ "name": "tea.xpk", "fight": "tea", "url": "/files/tea.xpk" }] }), "tea"), None);
        assert_eq!(sibling_audio_url("/dist/tea.xpk", "tea").as_deref(), Some("/dist/tea-audio.xpk"));
        assert_eq!(sibling_audio_url("https://h.example/f/tea.xpk?v=1", "tea").as_deref(), Some("https://h.example/f/tea-audio.xpk"));
        assert_eq!(sibling_audio_url("/dist/tea-public.xpk", "tea"), None, "the public archive has no sound");
        assert_eq!(sibling_audio_url("../packs/tea", "tea"), None);
    }

    #[test]
    fn placeholder_options_only_without_the_game_files() {
        let Ok(pack) = load_native(concat!(env!("CARGO_MANIFEST_DIR"), "/../../packs/tea")) else { return };
        let opts = placeholder_options(&pack);
        if pack.file("game/index.toml").is_some() {
            assert!(opts.is_empty());
        } else {
            assert!(opts.iter().any(|(k, on)| k == "show_clone_text" && *on));
        }
    }

    #[test]
    fn lpdu_waymarks_match_the_reference_preset() {
        let pack = load_native(concat!(env!("CARGO_MANIFEST_DIR"), "/../../packs/tea")).unwrap();
        let w = read_waymarks(&pack, "lpdu").unwrap();
        // LPDU TEA markers. A north, B north-east, C south, D west.
        let a = w.iter().find(|m| m.label == "A").unwrap().pos;
        let d = w.iter().find(|m| m.label == "D").unwrap().pos;
        assert!((a.x - 100.018).abs() < 1e-9 && (a.z - 86.689).abs() < 1e-9);
        assert!((d.x - 86.238).abs() < 1e-9 && (d.z - 100.036).abs() < 1e-9);
        assert_eq!(w.len(), 8);
    }

    #[test]
    fn dsr_presets_follow_the_manifest_even_after_rewind() {
        let pack = load_native(concat!(env!("CARGO_MANIFEST_DIR"), "/../../packs/dsr")).unwrap();
        let defs = pack.run_defs("lpdu").unwrap();
        let table = phase_waymarks(&pack, "lpdu", defs.phases.iter().map(|p| p.id.as_str()));
        assert_eq!(defs.phases[4].id, "intermission");
        assert_eq!(defs.phases[7].id, "p7");
        assert_eq!(table[0][0].pos, GVec2::new(91.5, 95.0));
        for w in &table[1..] {
            assert_eq!(w.len(), 8);
            assert!(w.iter().enumerate().all(|(i, m)| m.index == i));
            assert_eq!(w[0].pos, GVec2::new(99.968, 80.914));
            assert_eq!(w[4].pos, GVec2::new(99.902, 119.474));
            assert_eq!(w[6].pos, GVec2::new(81.041, 99.972));
        }
    }
}
