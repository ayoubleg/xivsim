//! Model viewer: `xivsim --model <key> [--pack dir]` (web: `?model=<key>`). `<key>` is a pack npc key (`alex`), an
//! NPC oid (`11347` or `0x2C53`), a role (`mt`, `h2`, ... `r2`, or the seat keys `t1`..`r2`), `players` (the 8
//! players), `npcs` (every NPC model of the index) or `all`. Models stand on a grey floor in a row (west to east),
//! facing the camera, each with its hitbox ring (ids.toml) and, on its left, the 1.7 x 0.5 reference capsule of the
//! fight's placeholder; the `--face <deg>` option turns them (compass bearing, default 180 = south, towards the
//! default camera). Camera: `--cam-bearing` (compass direction it looks along, default 0 = north), `--cam-pitch`
//! (degrees below the horizon, default 15), `--cam-dist` (default: fit), `--look-y`, `--fov` (default 45).
//! These options are only the starting view; the mouse then moves it: left drag orbits around the aimed point (bearing,
//! pitch), wheel changes the distance, right or middle drag pans the aimed point (height and sideways), `R` returns
//! to the starting view.
//! `--shot <png>` saves one screenshot once every model is loaded (+ 20 frames), `--exit-after <s>` quits.
//! `--anim <clip>` plays that clip (game name, e.g. `cbbm_pc_ded`) on every model that has it, the others their idle;
//! `--anim-t <s>` freezes it at that clip time (default: looping on real time).

use bevy::prelude::*;
use bevy::window::{PresentMode, WindowResolution};
use xivsim_pack::Pack;
use xivsim_sim_core::Slot;

use super::index::{GameIndex, ModelKey};
use super::{spawn_instance, ActorsPluginViewer, Models};
use crate::game::args::{parse_seat, raw_args};
use crate::game::shapes::{bearing_rot, flat_mesh, ring};

pub fn requested() -> bool {
    raw_args().iter().any(|a| a == "--model" || a == "--chara" || a == "--chara-dat" || a == "--glamourer" || a == "--appearance" || a == "--meddle" || a == "--meddle-as-look")
}

#[derive(Resource, Clone)]
struct ViewerArgs {
    what: String,
    pack: String,
    face: f32,
    bearing: f32,
    pitch: f32,
    dist: Option<f32>,
    look_y: Option<f32>,
    fov: f32,
    shot: Option<String>,
    exit_after: Option<f64>,
    width: u32,
    height: u32,
    /// `--anim <clip>` / `--anim-t <s>` (docs/tech/animation.md)
    anim: super::animate::ViewerClip,
    /// `--chara <file>` (native): a character file drawn from the game folder `--game-dir <dir>` (else `XIVSIM_GAME_DIR`)
    #[cfg_attr(target_arch = "wasm32", allow(dead_code))]
    chara: Option<String>,
    #[cfg_attr(target_arch = "wasm32", allow(dead_code))]
    game_dir: Option<String>,
    /// `--chara-dat <file or slot number>` (native): a saved appearance file of the game (`FFXIV_CHARA_NN.dat`), no equipment
    #[cfg_attr(target_arch = "wasm32", allow(dead_code))]
    chara_dat: Option<String>,
    /// `--glamourer <text or json file>` (native): a design of the game plugin Glamourer (shared text or design file)
    #[cfg_attr(target_arch = "wasm32", allow(dead_code))]
    glamourer: Option<String>,
    /// `--appearance <name or id>` (native): an appearance of the player's local library
    #[cfg_attr(target_arch = "wasm32", allow(dead_code))]
    appearance: Option<String>,
    /// `--meddle-as-look <export folder>` (native): a Meddle export rebuilt by the assembler from its blob (chara-import.md 21)
    #[cfg_attr(target_arch = "wasm32", allow(dead_code))]
    meddle_as_look: Option<String>,
    /// `--meddle <export folder> --meddle-role <role>` (native): the same export loaded as it is (the reference of the comparison);
    /// the role (`mt`, `h1`...) is the pack player whose animation data it borrows
    #[cfg_attr(target_arch = "wasm32", allow(dead_code))]
    meddle: Option<String>,
    #[cfg_attr(target_arch = "wasm32", allow(dead_code))]
    meddle_role: Option<String>,
}

fn parse() -> ViewerArgs {
    let a = raw_args();
    let mut v = ViewerArgs {
        what: "all".into(),
        pack: if cfg!(target_arch = "wasm32") { "../packs/tea".into() } else { "packs/tea".into() },
        face: 180.0,
        bearing: 0.0,
        pitch: 15.0,
        dist: None,
        look_y: None,
        fov: 45.0,
        shot: None,
        exit_after: None,
        width: 1600,
        height: 900,
        anim: Default::default(),
        chara: None,
        game_dir: None,
        chara_dat: None,
        glamourer: None,
        appearance: None,
        meddle_as_look: None,
        meddle: None,
        meddle_role: None,
    };
    let mut i = 1;
    while i < a.len() {
        let val = a.get(i + 1).cloned().unwrap_or_default();
        match a[i].as_str() {
            "--model" => v.what = val,
            "--pack" => v.pack = val,
            "--chara" => v.chara = Some(val),
            "--chara-dat" => v.chara_dat = Some(val),
            "--glamourer" => v.glamourer = Some(val),
            "--appearance" => v.appearance = Some(val),
            "--meddle-as-look" => v.meddle_as_look = Some(val),
            "--meddle" => v.meddle = Some(val),
            "--meddle-role" => v.meddle_role = Some(val),
            "--game-dir" => v.game_dir = Some(val),
            "--face" => v.face = val.parse().unwrap_or(v.face),
            "--cam-bearing" => v.bearing = val.parse().unwrap_or(v.bearing),
            "--cam-pitch" => v.pitch = val.parse().unwrap_or(v.pitch),
            "--cam-dist" => v.dist = val.parse().ok(),
            "--look-y" => v.look_y = val.parse().ok(),
            "--fov" => v.fov = val.parse().unwrap_or(v.fov),
            "--shot" => v.shot = Some(val),
            "--exit-after" => v.exit_after = val.parse().ok(),
            "--anim" => v.anim.clip = Some(val),
            "--anim-t" => v.anim.at = val.parse().ok(),
            "--size" => {
                if let Some((w, h)) = val.split_once('x') {
                    v.width = w.parse().unwrap_or(v.width);
                    v.height = h.parse().unwrap_or(v.height);
                }
            }
            _ => {
                i += 1;
                continue;
            }
        }
        i += 2;
    }
    v
}

#[derive(Resource, Default)]
struct ViewerState {
    inbox: std::sync::Arc<std::sync::Mutex<Option<Result<Pack, String>>>>,
    pack: Option<Pack>,
    /// (key, label, hitbox)
    entries: Vec<(ModelKey, String, f32)>,
    placed: bool,
    frames_since_placed: u32,
    /// real seconds when the models were placed (the shot waits 4 s more: pipelines compile)
    placed_at: f64,
    shot_done: bool,
}

pub fn run() {
    let args = parse();
    let mut app = App::new();
    app.add_plugins(crate::default_plugins().set(WindowPlugin {
        primary_window: Some(crate::game::args::window(Window {
            title: "xivsim models".into(),
            present_mode: PresentMode::AutoNoVsync,
            resolution: WindowResolution::new(args.width, args.height).with_scale_factor_override(1.0),
            canvas: Some("#xivsim".into()),
            fit_canvas_to_parent: true,
            ..default()
        })),
        ..default()
    }))
    .add_plugins(ActorsPluginViewer)
    .insert_resource(ClearColor(Color::srgb(0.06, 0.06, 0.07)))
    .insert_resource(args.anim.clone())
    .insert_resource(args)
    .init_resource::<ViewerState>()
    .add_systems(Startup, start)
    .add_systems(Update, (mount, super::receive_models, place, super::animate::viewer_animate, orbit, shoot).chain());
    app.run();
}

fn start(args: Res<ViewerArgs>, state: Res<ViewerState>, mut commands: Commands, mut meshes: ResMut<Assets<Mesh>>, mut mats: ResMut<Assets<StandardMaterial>>) {
    let inbox = state.inbox.clone();
    let dir = args.pack.clone();
    #[cfg(not(target_arch = "wasm32"))]
    {
        *inbox.lock().unwrap() = Some(crate::game::load::load_native(&dir));
    }
    #[cfg(target_arch = "wasm32")]
    wasm_bindgen_futures::spawn_local(async move {
        let r = crate::game::load::load_web(dir).await;
        *inbox.lock().unwrap() = Some(r);
    });
    commands.spawn((
        Mesh3d(meshes.add(Plane3d::default().mesh().size(400.0, 400.0))),
        MeshMaterial3d(mats.add(StandardMaterial { base_color: Color::srgb(0.3, 0.3, 0.29), perceptual_roughness: 1.0, ..default() })),
        Transform::default(),
    ));
    // the ground only (models light themselves from ModelLighting): same direction as the model light
    let d = xivsim_render::model::ModelLighting::default().sun_dir;
    commands.spawn((DirectionalLight { illuminance: 6000.0, shadow_maps_enabled: false, ..default() }, Transform::default().looking_to(-d, Vec3::Y)));
    commands.spawn((Camera3d::default(), Projection::Perspective(PerspectiveProjection { fov: args.fov.to_radians(), ..default() }), Transform::from_xyz(0.0, 3.0, 10.0)));
}

/// The environment cube of the level the pack shows (its first `ambient` file with the extension `.tex`: the decor reads the same
/// one), for the characters' reflection in a viewer that has no level. `None` when the pack does not carry it.
fn pack_env_cube(pack: &Pack) -> Option<Image> {
    let index: toml::Table = std::str::from_utf8(&pack.file("game/index.toml")?.bytes).ok()?.parse().ok()?;
    let amb = index.get("territory")?.as_table()?.values().find_map(|t| t.get("ambient")?.as_array()?.first()?.as_str())?;
    let path = format!("game/{}.tex", amb.strip_suffix(".amb")?);
    let tex = xivsim_xivformats::tex::TexFile::parse(&pack.file(&path)?.bytes).ok()?;
    let cube = xivsim_render::bg::cpu::cube_texture(&path, &tex).ok()?;
    Some(xivsim_render::bg::env_cube_image(&cube))
}

/// Resolves `--model` into keys once the pack is mounted, and asks for them.
fn mount(
    args: Res<ViewerArgs>,
    mut state: ResMut<ViewerState>,
    mut models: ResMut<Models>,
    real: Res<Time<Real>>,
    mut lighting: ResMut<xivsim_render::model::ModelLighting>,
    mut images: ResMut<Assets<Image>>,
) {
    if state.pack.is_none() {
        let Some(r) = state.inbox.lock().unwrap().take() else { return };
        match r {
            Ok(p) => state.pack = Some(p),
            Err(e) => {
                error!("XIVSIM_MODEL_FAIL pack: {e}");
                return;
            }
        }
        if let Some(cube) = state.pack.as_ref().and_then(pack_env_cube) {
            lighting.env = Some(images.add(cube));
        }
        // `--chara`: the character of a file, its files read from the game folder (the pack only stays mounted for the viewer's own needs)
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(file) = &args.chara {
            let game = args.game_dir.clone().or_else(|| std::env::var("XIVSIM_GAME_DIR").ok());
            let Some(game) = game else {
                error!("XIVSIM_MODEL_FAIL --chara needs --game-dir <folder> (or the XIVSIM_GAME_DIR variable)");
                return;
            };
            match super::chara::load(file, &game) {
                Ok((index, reader, notes)) => {
                    for n in &notes {
                        warn!("XIVSIM_MODEL chara {n}");
                    }
                    models.init_game_dir(reader, index);
                    // the same ring and capsule as the player placeholder (hitbox 0.5, ids.toml `[player]`)
                    state.entries = vec![(ModelKey::Npc(super::chara::CHARA_OID), format!("chara {file}"), 0.5)];
                }
                Err(e) => error!("XIVSIM_MODEL_FAIL chara: {e}"),
            }
            return;
        }
        // `--chara-dat`: the appearance of a saved game file (a path, or the slot number in the game's own folder)
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(file) = &args.chara_dat {
            let game = args.game_dir.clone().or_else(|| std::env::var("XIVSIM_GAME_DIR").ok());
            let Some(game) = game else {
                error!("XIVSIM_MODEL_FAIL --chara-dat needs --game-dir <folder> (or the XIVSIM_GAME_DIR variable)");
                return;
            };
            let path = match file.parse::<u32>() {
                Ok(n) => match super::chara_dat_list::list_default().into_iter().find(|e| e.number == n) {
                    Some(e) => e.path.to_string_lossy().into_owned(),
                    None => {
                        error!("XIVSIM_MODEL_FAIL chara-dat: no appearance file number {n} in the game's folder");
                        return;
                    }
                },
                Err(_) => file.clone(),
            };
            match super::chara::load_dat(&path, &game) {
                Ok((index, reader, notes)) => {
                    for n in &notes {
                        warn!("XIVSIM_MODEL chara-dat {n}");
                    }
                    models.init_game_dir(reader, index);
                    state.entries = vec![(ModelKey::Npc(super::chara::CHARA_OID), format!("chara-dat {file}"), 0.5)];
                }
                Err(e) => error!("XIVSIM_MODEL_FAIL chara-dat: {e}"),
            }
            return;
        }
        // `--glamourer`: a design of the plugin, its item ids read in the game's item table
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(file) = &args.glamourer {
            let game = args.game_dir.clone().or_else(|| std::env::var("XIVSIM_GAME_DIR").ok());
            let Some(game) = game else {
                error!("XIVSIM_MODEL_FAIL --glamourer needs --game-dir <folder> (or the XIVSIM_GAME_DIR variable)");
                return;
            };
            match super::chara::load_glamourer(file, &game) {
                Ok((index, reader, notes)) => {
                    for n in &notes {
                        warn!("XIVSIM_MODEL glamourer {n}");
                    }
                    models.init_game_dir(reader, index);
                    state.entries = vec![(ModelKey::Npc(super::chara::CHARA_OID), "glamourer design".to_string(), 0.5)];
                }
                Err(e) => error!("XIVSIM_MODEL_FAIL glamourer: {e}"),
            }
            return;
        }
        // `--meddle-as-look`: a Meddle export rebuilt by the assembler from its blob
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(folder) = &args.meddle_as_look {
            let Some(game) = args.game_dir.clone().or_else(|| std::env::var("XIVSIM_GAME_DIR").ok()) else {
                error!("XIVSIM_MODEL_FAIL --meddle-as-look needs --game-dir <folder> (or the XIVSIM_GAME_DIR variable)");
                return;
            };
            match super::chara::load_meddle_look(folder, &game) {
                Ok((index, reader, notes)) => {
                    for n in &notes {
                        warn!("XIVSIM_MODEL meddle-as-look {n}");
                    }
                    models.init_game_dir(reader, index);
                    state.entries = vec![(ModelKey::Npc(super::chara::CHARA_OID), "meddle as look".to_string(), 0.5)];
                }
                Err(e) => error!("XIVSIM_MODEL_FAIL meddle-as-look: {e}"),
            }
            return;
        }
        // `--meddle`: the export as it is, animated by the data of a pack player (`--meddle-role`)
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(folder) = &args.meddle {
            let path = std::path::Path::new(folder);
            let (Some(parent), Some(leaf)) = (path.parent(), path.file_name()) else {
                error!("XIVSIM_MODEL_FAIL --meddle {folder:?}: not a folder name");
                return;
            };
            let (leaf, parent) = (leaf.to_string_lossy().into_owned(), parent.to_string_lossy().replace('\\', "/"));
            let stem = match super::chara::meddle_blob(folder) {
                Ok((s, _)) => s,
                Err(e) => {
                    error!("XIVSIM_MODEL_FAIL meddle: {e}");
                    return;
                }
            };
            let role = args.meddle_role.clone().unwrap_or_else(|| "mt".into());
            let pack = state.pack.as_ref().unwrap();
            let index = GameIndex::of(pack).and_then(|ix| ix.with_meddle_player("meddle", &leaf, &stem, &role));
            match index {
                Ok(ix) => {
                    models.init_with_extra_root(pack, &args.pack, &parent);
                    // the pack's own index is replaced by the one that has the export (same pack, one more player)
                    models.replace_index(ix);
                    state.entries = vec![(ModelKey::Player("meddle".into()), format!("meddle {stem}"), 0.5)];
                }
                Err(e) => error!("XIVSIM_MODEL_FAIL meddle: {e}"),
            }
            return;
        }
        // `--appearance`: an appearance of the local library (the player's own folder, `APPDATA` of the process), its files read from the game folder
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(key) = &args.appearance {
            let game = args.game_dir.clone().or_else(|| std::env::var("XIVSIM_GAME_DIR").ok());
            let Some(game) = game else {
                error!("XIVSIM_MODEL_FAIL --appearance needs --game-dir <folder> (or the XIVSIM_GAME_DIR variable)");
                return;
            };
            let lib = match super::appearance_store::open_default() {
                Ok(l) => l,
                Err(e) => {
                    error!("XIVSIM_MODEL_FAIL appearance library: {e}");
                    return;
                }
            };
            for (id, why) in &lib.skipped {
                warn!("XIVSIM_MODEL appearance library: {id} skipped: {why}");
            }
            let Some(id) = lib.resolve(key).map(String::from) else {
                error!("XIVSIM_MODEL_FAIL appearance: no appearance named or numbered {key:?} in the library ({} saved)", lib.len());
                return;
            };
            let Some(a) = lib.get(&id) else { return };
            match super::chara::load_appearance(a, &game) {
                Ok((index, reader, notes)) => {
                    for n in &notes {
                        warn!("XIVSIM_MODEL appearance {n}");
                    }
                    models.init_game_dir(reader, index);
                    state.entries = vec![(ModelKey::Npc(super::chara::CHARA_OID), format!("appearance {id}"), 0.5)];
                }
                Err(e) => error!("XIVSIM_MODEL_FAIL appearance: {e}"),
            }
            return;
        }
        let pack = state.pack.as_ref().unwrap();
        models.init(pack, &args.pack);
        let ix = match GameIndex::of(pack) {
            Ok(i) => i,
            Err(e) => {
                error!("XIVSIM_MODEL_FAIL {e}");
                return;
            }
        };
        let hitbox_of = |oid: u32| pack.ids.npcs.values().find(|d| d.oid == oid).map(|d| d.hitbox as f32).unwrap_or(0.0);
        let player = |s: Slot| super::index::player_of(pack, s).map(|f| (ModelKey::Player(f), format!("{} ({})", s.key(), pack.party_roles.get(s.key()).and_then(|r| r.job.clone()).unwrap_or_default()), 0.5f32));
        let mut entries: Vec<(ModelKey, String, f32)> = Vec::new();
        let w = args.what.as_str();
        let npcs = || {
            ix.npc_oids()
                .into_iter()
                .filter(|(_, _, k)| k == "monster" || k == "demihuman")
                .map(|(o, names, _)| (ModelKey::Npc(o), format!("{} {o:#X}", names.join(",")), hitbox_of(o)))
                .collect::<Vec<_>>()
        };
        if w == "all" || w == "npcs" {
            entries.extend(npcs());
        }
        if w == "all" || w == "players" {
            entries.extend(Slot::ALL.iter().filter_map(|s| player(*s)));
        }
        if entries.is_empty() {
            if let Some(s) = parse_seat(w) {
                entries.extend(player(s));
            } else if let Some(o) = ix.oid_of_name(w).or_else(|| w.parse().ok()).or_else(|| u32::from_str_radix(w.trim_start_matches("0x").trim_start_matches("0X"), 16).ok().filter(|_| w.starts_with("0x") || w.starts_with("0X"))) {
                entries.push((ModelKey::Npc(o), format!("{w} {o:#X}"), hitbox_of(o)));
            } else {
                error!("XIVSIM_MODEL_FAIL --model {w:?}: not a pack npc key, oid, role, players, npcs or all");
            }
        }
        info!("XIVSIM_MODEL viewer: {} model(s): {:?}", entries.len(), entries.iter().map(|e| e.1.clone()).collect::<Vec<_>>());
        state.entries = entries;
    }
    let now = real.elapsed_secs_f64();
    let pack = state.pack.as_ref().unwrap();
    for (k, _, _) in &state.entries {
        models.request(pack, k, now);
    }
}

/// Once every entry is loaded or failed: lays them out west to east by their footprint and aims the camera.
#[allow(clippy::too_many_arguments)]
fn place(
    args: Res<ViewerArgs>,
    mut state: ResMut<ViewerState>,
    models: Res<Models>,
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut mats: ResMut<Assets<StandardMaterial>>,
    mut cam: Query<&mut Transform, With<Camera3d>>,
) {
    if state.placed || state.entries.is_empty() {
        if state.placed {
            state.frames_since_placed += 1;
        }
        return;
    }
    let pending = state.entries.iter().any(|(k, _, _)| matches!(models.states.get(k), None | Some(super::ModelState::Loading)));
    if pending {
        return;
    }
    state.placed = true;
    let ring_m = mats.add(StandardMaterial { base_color: Color::srgb(1.0, 0.85, 0.3), unlit: true, ..default() });
    let caps_m = mats.add(StandardMaterial { base_color: Color::srgba(0.3, 0.6, 1.0, 1.0), ..default() });
    let mut x = 0.0f32;
    let mut top = 1.7f32;
    let mut spots = Vec::new();
    for (k, label, hitbox) in &state.entries {
        // half footprint: the model's x / z extent (scaled) or its hitbox, plus room for the reference capsule
        let mut half = hitbox.max(0.5);
        if let Some((lo, hi)) = models.ready(k).and_then(|a| a.bounds.map(|b| (b, a.scale))).map(|((lo, hi), s)| (lo * s, hi * s)) {
            half = half.max(lo.x.abs()).max(hi.x.abs()).max(lo.z.abs()).max(hi.z.abs());
            top = top.max(hi.y);
        }
        let half = half + 1.2;
        x += half;
        spots.push((k.clone(), label.clone(), x, *hitbox));
        x += half;
    }
    let shift = x * 0.5;
    for (k, label, cx, hitbox) in spots {
        let at = Vec3::new(cx - shift, 0.0, 0.0);
        let root = commands.spawn((Transform::from_translation(at).with_rotation(bearing_rot(args.face as f64)), Visibility::default())).id();
        match models.ready(&k) {
            Some(a) => {
                let id = spawn_instance(&mut commands, Some(root), a);
                commands.entity(id).insert((super::animate::ViewerAnim(k.clone()), xivsim_render::model::JointPose::default()));
                info!("XIVSIM_MODEL viewer {label} at x {:.2}", at.x);
            }
            None => {
                let why = match models.states.get(&k) {
                    Some(super::ModelState::Failed(e)) => e.as_str(),
                    _ => "not loaded",
                };
                warn!("XIVSIM_MODEL viewer {label}: {why}; capsule only");
            }
        }
        if hitbox > 0.0 {
            commands.spawn((
                Mesh3d(meshes.add(flat_mesh(ring((hitbox - 0.05).max(0.0), hitbox, 96), 0.0))),
                MeshMaterial3d(ring_m.clone()),
                Transform::from_translation(at + Vec3::Y * 0.01),
            ));
        }
        // reference capsule 1.7 x 0.5 (the fight's player placeholder) west of the model's hitbox
        commands.spawn((
            Mesh3d(meshes.add(Capsule3d::new(0.25, 1.2))),
            MeshMaterial3d(caps_m.clone()),
            Transform::from_translation(at + Vec3::new(-(hitbox.max(0.5) + 0.6), 0.85, 0.0)),
        ));
        top = top.max(hitbox * 2.0);
    }
    // camera: look at the row's centre
    let look = Vec3::new(0.0, args.look_y.unwrap_or(top * 0.4), 0.0);
    let span = (x * 0.5).max(top);
    let dist = args.dist.unwrap_or(span / (args.fov.to_radians() * 0.5).tan() * 1.1 + 2.0);
    let home = CamView { look, bearing: args.bearing.to_radians(), pitch: args.pitch.to_radians(), dist };
    if let Ok(mut t) = cam.single_mut() {
        *t = home.transform();
    }
    commands.insert_resource(ViewerCam { view: home, home });
}

/// Orbit camera state: the aimed point, compass bearing and pitch (radians, below the horizon) and the distance to it.
#[derive(Clone, Copy)]
pub struct CamView {
    pub look: Vec3,
    pub bearing: f32,
    pub pitch: f32,
    pub dist: f32,
}

impl CamView {
    /// The camera's place: `dist` back from `look`, along the bearing (0 = north) and the pitch below the horizon.
    pub fn transform(&self) -> Transform {
        let (b, p) = (self.bearing, self.pitch);
        let fwd = Vec3::new(b.sin() * p.cos(), -p.sin(), -b.cos() * p.cos());
        Transform::from_translation(self.look - fwd * self.dist).looking_at(self.look, Vec3::Y)
    }
}

/// Inserted once the models are placed: the current view and the starting one (the command line options, `R` returns to it).
#[derive(Resource)]
struct ViewerCam {
    view: CamView,
    home: CamView,
}

/// Left drag orbits, wheel zooms, right or middle drag pans the aimed point, `R` resets. Nothing happens without input,
/// so `--shot` keeps the exact command-line view.
fn orbit(
    cam: Option<ResMut<ViewerCam>>,
    buttons: Res<ButtonInput<MouseButton>>,
    keys: Res<ButtonInput<KeyCode>>,
    motion: Res<bevy::input::mouse::AccumulatedMouseMotion>,
    scroll: Res<bevy::input::mouse::AccumulatedMouseScroll>,
    mut cam_t: Query<&mut Transform, With<Camera3d>>,
) {
    let Some(mut cam) = cam else { return };
    let before = cam.view;
    let d = motion.delta;
    if buttons.pressed(MouseButton::Left) {
        cam.view.bearing += d.x * 0.006;
        cam.view.pitch = (cam.view.pitch + d.y * 0.006).clamp(-1.5, 1.5);
    }
    if buttons.pressed(MouseButton::Right) || buttons.pressed(MouseButton::Middle) {
        let t = cam.view.transform();
        let k = cam.view.dist * 0.0015;
        cam.view.look += (-t.right().as_vec3() * d.x + t.up().as_vec3() * d.y) * k;
    }
    if scroll.delta.y != 0.0 {
        let step = if scroll.unit == bevy::input::mouse::MouseScrollUnit::Line { 0.1 } else { 0.01 };
        cam.view.dist = (cam.view.dist * (1.0 - scroll.delta.y * step).clamp(0.2, 5.0)).clamp(0.3, 400.0);
    }
    if keys.just_pressed(KeyCode::KeyR) {
        cam.view = cam.home;
    }
    let v = cam.view;
    if v.look != before.look || v.bearing != before.bearing || v.pitch != before.pitch || v.dist != before.dist {
        if let Ok(mut t) = cam_t.single_mut() {
            *t = v.transform();
        }
    }
}

fn shoot(args: Res<ViewerArgs>, mut state: ResMut<ViewerState>, real: Res<Time<Real>>, mut commands: Commands) {
    if state.placed && state.placed_at == 0.0 {
        state.placed_at = real.elapsed_secs_f64();
    }
    if !state.shot_done && state.placed && state.frames_since_placed >= 20 && real.elapsed_secs_f64() - state.placed_at >= 4.0 {
        state.shot_done = true;
        if let Some(path) = args.shot.clone() {
            info!("XIVSIM_SHOT {path}");
            #[cfg(not(target_arch = "wasm32"))]
            {
                use bevy::render::view::screenshot::{save_to_disk, Screenshot};
                commands.spawn(Screenshot::primary_window()).observe(save_to_disk(path));
            }
        }
    }
    let shot_wait = args.shot.is_some() && (!state.shot_done || real.elapsed_secs_f64() - state.placed_at < 5.0);
    if args.exit_after.is_some_and(|t| real.elapsed_secs_f64() >= t) && !shot_wait {
        commands.write_message(AppExit::Success);
    }
}
