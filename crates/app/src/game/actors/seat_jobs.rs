//! The job each seat is shown with (docs/tech/pack-format.md section 11).
//!
//! Order, for every seat and every platform: (1) the job its look FORCES (`"job"` of the appearance file, kept in the index entry of the
//! figure and so carried by the description of a shared look); (2) the job DEDUCED from the main-hand weapon of the look drawn on the
//! seat (its model, `set` and weapon type, through [`WeaponJobs`]: the pack's `game/weapon_jobs.toml`, which the page and any machine
//! without the game can read; natively without that file, the installation's item table); (3) the `job` of the role in `party.toml`
//! (what [`crate::ui::fight::seat_job`] falls back to). The host confirms a compatible personal job for combat actions.
//!
//! The look drawn on a seat is the one `attach_models` picks: the local player's own (library appearance) on the seat they sit on,
//! another player's shared look, or the assembled default player of the role. The local player's own converted skin carries its class
//! (their choice in the creator, else the `job` of the skin's index snippet). Only the job id is needed for combat.
//! Other players learn that job from the host even when the 3D model has not loaded.

use std::sync::{Arc, Mutex, RwLock};

use bevy::prelude::*;
use xivsim_render::model::load::FileReader;
use xivsim_sim_core::Slot;
use xivsim_xivformats::items::{pick_job, WeaponJobs};

use super::{reader, Models};
use crate::game::skinshare::SeatLooks;
use crate::game::{Opts, Shown, Static};
use crate::ui::icons::classjob_id;

/// The jobs of the seats that a look decides (`None` = the role's job from `party.toml`), shared with the interface through
/// [`Static`] so that every place that shows a job reads the one answer.
#[derive(Clone, Default)]
pub struct SeatJobs(Arc<RwLock<[Option<u32>; 8]>>);

impl SeatJobs {
    pub fn get(&self, s: Slot) -> Option<u32> {
        self.0.read().unwrap_or_else(|e| e.into_inner())[s.index()]
    }

    fn set(&self, s: Slot, job: Option<u32>) {
        let mut a = self.0.write().unwrap_or_else(|e| e.into_inner());
        if a[s.index()] != job {
            a[s.index()] = job;
        }
    }
}

/// The order of the job shown: the look's forced job, else the weapon's, else the role's.
pub fn resolve(forced: Option<&str>, weapon: Option<(u16, u16)>, table: Option<&WeaponJobs>, declared: Option<u32>) -> Option<u32> {
    pick_job(forced.and_then(classjob_id), weapon.and_then(|(set, ty)| table.and_then(|t| t.job_of(set, ty))), declared)
}

/// The table of the installation, for a machine whose pack has no `game/weapon_jobs.toml`.
#[cfg(not(target_arch = "wasm32"))]
pub fn weapon_jobs_of_game(game_dir: &str) -> Result<WeaponJobs, String> {
    use xivsim_xivformats::excel::Language;
    use xivsim_xivformats::items::{ItemSheet, JobCategories};
    let dir = super::chara::GameDir::open(game_dir)?;
    let items = ItemSheet::load(dir.as_ref(), Language::English).map_err(|e| format!("item table: {e}"))?;
    let cats = JobCategories::load(dir.as_ref()).map_err(|e| format!("job categories: {e}"))?;
    Ok(WeaponJobs::from_sheets(&items, &cats))
}

type Inbox = Arc<Mutex<Option<Option<WeaponJobs>>>>;

enum Load {
    Start,
    Wait(Inbox, String),
    Done(String),
}

/// The weapon table of the mounted pack, read once per pack.
#[derive(Resource)]
pub struct JobTable {
    load: Load,
    table: Option<Arc<WeaponJobs>>,
}

impl Default for JobTable {
    fn default() -> Self {
        JobTable { load: Load::Start, table: None }
    }
}

fn start(roots: Vec<String>, game_dir: Option<String>) -> Inbox {
    let inbox: Inbox = Arc::default();
    let out = inbox.clone();
    super::spawn_load("weapon-jobs", async move {
        let from_pack = match (reader::PackReader { roots }).read(WeaponJobs::PATH).await {
            Ok(bytes) => String::from_utf8(bytes).ok().map(|t| WeaponJobs::parse(&t)),
            Err(_) => None,
        };
        #[cfg(not(target_arch = "wasm32"))]
        let from_pack = from_pack.or_else(|| game_dir.as_deref().and_then(|d| weapon_jobs_of_game(d).ok()));
        #[cfg(target_arch = "wasm32")]
        let _ = game_dir;
        *out.lock().unwrap_or_else(|e| e.into_inner()) = Some(from_pack);
    });
    inbox
}

/// The class selected in the creator is already known while the model is
/// loading. It also works without a local game installation. As for the
/// appearance itself, the fight schedule reloads this once per fight.
pub struct OwnJob {
    forced: Option<String>,
    weapon: Option<(u16, u16)>,
}

impl Default for OwnJob {
    fn default() -> Self {
        #[cfg(target_arch = "wasm32")]
        if let Some(root) = crate::game::webio::appearance().and_then(|s| toml::from_str(&s).ok()) {
            let (forced, weapon) = super::index::GameIndex::from_root(root).job_sources(super::chara::CHARA_OID);
            return Self { forced, weapon };
        }
        #[cfg(not(target_arch = "wasm32"))]
        if !crate::game::args::raw_args().iter().any(|a| a == "--appearance-skin") {
            if let Ok(lib) = super::appearance_store::open_default() {
                if let Some(active) = lib.active() {
                    return Self {
                        forced: active.job_override().map(str::to_owned),
                        weapon: active.main_hand.as_ref().map(|w| (w.set, w.kind)),
                    };
                }
            }
        }
        Self { forced: None, weapon: None }
    }
}

/// Announce an explicit job before the first replay tick. A native client
/// can also identify an imported character directly from the pack's table.
pub fn starting_job(path: &str, pack: &xivsim_pack::Pack) -> Option<u8> {
    let active = OwnJob::default();
    if let Some(row) = active.forced.as_deref().and_then(xivsim_pack::jobs::id) {
        return Some(row);
    }
    let (set, kind) = active.weapon?;
    let mut table = pack.file(WeaponJobs::PATH).map(|f| WeaponJobs::parse(f.text()));
    #[cfg(not(target_arch = "wasm32"))]
    if table.is_none() {
        table = reader::layer_roots(path, pack.base_id.as_deref()).into_iter().find_map(|r| {
            let data = xivsim_pack::xpk::read_file(&format!("{r}/{}", WeaponJobs::PATH)).ok()?;
            Some(WeaponJobs::parse(std::str::from_utf8(&data).ok()?))
        });
    }
    #[cfg(target_arch = "wasm32")]
    let _ = path;
    table?.job_of(set, kind).and_then(|row| u8::try_from(row).ok())
}

/// Reads the table, then sets the job of each seat from the look drawn on it.
pub fn update(st: Option<Res<Static>>, shown: Res<Shown>, models: Res<Models>, looks: Res<SeatLooks>, opts: Res<Opts>, settings: Option<Res<crate::ui::settings::UiSettings>>, mut tab: ResMut<JobTable>,
    mut outbox: ResMut<crate::game::Outbox>, time: Res<Time<Real>>, mut sent: Local<Option<(Slot, Option<u8>, f64)>>, active: Local<OwnJob>) {
    let Some(st) = st else { return };
    let roots = reader::layer_roots(&opts.0.pack, st.pack.base_id.as_deref());
    let key = roots.join("|");
    let waiting = match &tab.load {
        Load::Done(k) if *k == key => None,
        Load::Wait(inbox, k) if *k == key => Some(inbox.clone()),
        _ => {
            #[cfg(not(target_arch = "wasm32"))]
            let dir = settings.as_ref().and_then(|s| super::local_look::game_dir(s));
            #[cfg(target_arch = "wasm32")]
            let dir = {
                let _ = &settings;
                None
            };
            tab.table = None;
            tab.load = Load::Wait(start(roots, dir), key.clone());
            None
        }
    };
    if let Some(found) = waiting.and_then(|inbox| inbox.lock().unwrap_or_else(|e| e.into_inner()).take()) {
        match &found {
            Some(t) => info!("XIVSIM_JOBS weapon table: {} models", t.len()),
            None => info!("XIVSIM_JOBS no weapon table in the pack: the roles' jobs of party.toml are shown"),
        }
        tab.table = found.map(Arc::new);
        tab.load = Load::Done(key);
    }
    let table = tab.table.as_deref();
    for s in Slot::ALL {
        let own = shown.seat == Some(s);
        let oid = figure_of_seat(&models, &looks, own, s);
        let (forced, weapon) = match own_skin_class(&models, own) {
            Some(job) => (Some(job), None),
            None => oid.and_then(|o| models.figure_index(o).map(|ix| ix.job_sources(o))).unwrap_or((None, None)),
        };
        let job = resolve(forced.as_deref(), weapon, table, None);
        if own {
            // A customized character takes precedence over the suggested pair.
            // The default assembled model is a fallback and must not cancel an
            // explicit assignment from the lobby or the Mitsheet.
            let custom = models.local_skin_key().is_some() || oid.is_some_and(|id| id != super::assembled_party::oid_of(s));
            let personal = resolve(active.forced.as_deref(), active.weapon, table, job.filter(|_| custom));
            if personal.is_none() && !matches!(tab.load, Load::Done(_)) { continue; }
            let desired = personal.and_then(|id| u8::try_from(id).ok())
                .filter(|id| st.defs.jobs.actions.get(&s).is_some_and(|jobs| jobs.contains_key(id)));
            let now = time.elapsed_secs_f64();
            if st.personal_jobs.get(&s).copied() == desired {
                *sent = None;
            } else if sent.is_none_or(|(slot, id, at)| slot != s || id != desired || now - at >= 0.5) {
                outbox.cmds.insert(0, xivsim_sim_core::CommandKind::SetJob(desired));
                *sent = Some((s, desired, now));
            }
        }
        if job != st.seat_jobs.get(s) {
            if let Some(j) = job {
                info!("XIVSIM_JOBS {} shows job {j} (forced {forced:?}, weapon {weapon:?})", s.key());
            }
            st.seat_jobs.set(s, job);
        }
    }
}

/// The class of the converted skin the local player wears on their own seat (the player's choice, else the skin's snippet): a skin has no
/// weapon model to read, so its selected class also supplies its compatible combat actions.
fn own_skin_class(models: &Models, own: bool) -> Option<String> {
    if !own || models.local_skin_key().is_none() {
        return None;
    }
    models.local_skin.as_ref().and_then(|s| s.job.clone())
}

/// The figure `attach_models` draws on a seat, when it is a look with an index: the local player's own on their seat, else another
/// player's shared look or the assembled default player.
fn figure_of_seat(models: &Models, looks: &SeatLooks, own: bool, s: Slot) -> Option<u32> {
    if own && models.local.is_some() && !models.failed(&super::index::ModelKey::Npc(super::chara::CHARA_OID)) {
        return Some(super::chara::CHARA_OID);
    }
    if own && models.local_skin_key().is_some() {
        return None;
    }
    looks.key_of(s).filter(|k| !models.failed(k)).and_then(|k| k.npc_oid())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game::actors::index::GameIndex;

    fn index_with(job: Option<&str>, set: u32, ty: u32) -> GameIndex {
        let f = xivsim_xivformats::chara_files::HumanFiles {
            race: "c0101".into(),
            parts: vec![xivsim_xivformats::chara_files::HumanPart { slot: "main_hand".into(), kind: "weapon", mdl: "w.mdl".into(), set, weapon_type: Some(ty), ..Default::default() }],
            job: job.map(String::from),
            ..Default::default()
        };
        GameIndex::from_root(crate::game::actors::chara::index_root(&f, 1.0))
    }

    /// What a pack's `game/weapon_jobs.toml` says, as text: the web reads exactly this (it cannot open the game's item table).
    fn table() -> WeaponJobs {
        WeaponJobs::parse("[weapon_job]\n\"401.96\" = 21\n\"2501.27\" = 32\n")
    }

    #[test]
    fn the_order_is_the_forced_job_then_the_weapon_then_the_role() {
        let t = table();
        let oid = crate::game::actors::chara::CHARA_OID;
        // a look with a weapon the table knows: its job, whatever the role says
        let ix = index_with(None, 401, 96);
        let (forced, weapon) = ix.job_sources(oid);
        assert_eq!((forced.as_deref(), weapon), (None, Some((401, 96))));
        assert_eq!(resolve(forced.as_deref(), weapon, Some(&t), Some(19)), Some(21), "weapon > party.toml");
        // the forced job of the look wins over the weapon, and it travels in the description of the figure
        let ix = index_with(Some("MNK"), 401, 96);
        let again = GameIndex::from_root(toml::from_str(&ix.root_text()).unwrap());
        let (forced, weapon) = again.job_sources(oid);
        assert_eq!(resolve(forced.as_deref(), weapon, Some(&t), Some(19)), classjob_id("MNK"), "forced > weapon");
        // an unknown weapon, or no table (a pack made before it, the web without the file): the role's job
        let ix = index_with(None, 999, 1);
        let (forced, weapon) = ix.job_sources(oid);
        assert_eq!(resolve(forced.as_deref(), weapon, Some(&t), Some(19)), Some(19), "unknown weapon: party.toml");
        assert_eq!(resolve(None, Some((401, 96)), None, Some(19)), Some(19), "no table: party.toml");
        // a forced abbreviation the program does not know is ignored, not shown
        assert_eq!(resolve(Some("???"), Some((401, 96)), Some(&t), Some(19)), Some(21));
        assert_eq!(resolve(None, None, None, None), None);
    }

    /// On the installation (skipped without `XIVSIM_GAME_DIR`): the table of the item sheet gives the eight default players' weapons the
    /// jobs of their roles, and the table survives the text of the pack file.
    #[test]
    fn the_installation_table_gives_the_default_players_their_jobs() {
        let Ok(game) = std::env::var("XIVSIM_GAME_DIR") else {
            eprintln!("XIVSIM_GAME_DIR is not set: game-file test skipped");
            return;
        };
        let t = weapon_jobs_of_game(&game).unwrap();
        assert!(t.len() > 500, "{} models", t.len());
        assert_eq!(WeaponJobs::parse(&t.to_text()), t);
        // MT w0401 b0096, OT w2501 b0027, H1 w2101 b0077, H2 w2701 b0036, M1 w0501 b0088, M2 w0342 b0001, R2 w2901 b0026
        for ((set, ty), job) in [((401, 96), "WAR"), ((2501, 27), "GNB"), ((2101, 77), "AST"), ((2701, 36), "SGE"), ((501, 88), "DRG"), ((342, 1), "MNK"), ((2901, 26), "PCT")] {
            assert_eq!(t.job_of(set, ty), classjob_id(job), "w{set:04} b{ty:04}");
        }
    }

    struct NoFiles;
    impl xivsim_skinshare::FileSource for NoFiles {
        fn read(&self, _: &str) -> Option<Vec<u8>> {
            None
        }
    }

    /// The local player's converted skin sets the job of their own seat (the choice, else the snippet's) and of no other seat; the role's
    /// job of `party.toml` (a machinist here) is only what shows when the skin says nothing.
    #[test]
    fn the_class_of_the_local_skin_is_the_job_of_the_own_seat_only() {
        let table: toml::Table = toml::from_str("race = \"c0201\"\njob = \"BRD\"\n").unwrap();
        let mut m = Models::default();
        assert_eq!(own_skin_class(&m, true), None, "no skin");
        m.set_local_skin(std::path::PathBuf::new(), Arc::new(NoFiles), table.clone(), None);
        assert_eq!(own_skin_class(&m, true).as_deref(), Some("BRD"));
        assert_eq!(own_skin_class(&m, false), None, "another seat keeps its role's job");
        let bard = resolve(own_skin_class(&m, true).as_deref(), None, None, classjob_id("MCH"));
        assert_eq!(bard, classjob_id("BRD"), "the skin's class over the seat's machinist");
        m.set_local_skin(std::path::PathBuf::new(), Arc::new(NoFiles), table, Some("DNC".into()));
        assert_eq!(own_skin_class(&m, true).as_deref(), Some("DNC"), "the player's own choice");
        let none: toml::Table = toml::from_str("race = \"c0201\"\n").unwrap();
        m.set_local_skin(std::path::PathBuf::new(), Arc::new(NoFiles), none, None);
        assert_eq!(own_skin_class(&m, true), None);
        assert_eq!(resolve(own_skin_class(&m, true).as_deref(), None, None, classjob_id("MCH")), classjob_id("MCH"), "no class: the role's job");
    }

    #[test]
    fn the_jobs_of_the_seats_are_shared_through_one_cell() {
        let c = SeatJobs::default();
        assert_eq!(c.get(Slot::R2), None);
        c.set(Slot::R2, Some(38));
        assert_eq!(c.clone().get(Slot::R2), Some(38));
        assert_eq!(c.get(Slot::T1), None);
    }
}
