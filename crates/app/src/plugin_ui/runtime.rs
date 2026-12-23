//! One host for all installed modules. Nothing is loaded from the working
//! directory, fight archives, the network, or paths supplied by another peer.
use super::{launcher, overlay, preferences};
use crate::game::{
    control::{GameCamera, Rig},
    Shown, Static,
};
use crate::ui::{
    fight::HudHidden,
    icons::Icons,
    settings::{Dirty, UiSettings},
};
use bevy::prelude::*;
use bevy_egui::{
    EguiContext, EguiPrimaryContextPass, EguiTextureHandle, EguiUserTextures, PrimaryEguiContext,
};
use xivsim_plugin_api::{self as api, Descriptor, Plugin as Extension};
use xivsim_sim_core::Slot;

struct Loaded {
    desc: Descriptor,
    instance: Box<dyn Extension>,
    toggle: bool,
    active: bool,
}
#[derive(Resource, Default)]
struct Modules(Vec<Loaded>);

fn modules(args: &[String]) -> Modules {
    let mut list = Modules::default();
    #[cfg(not(target_arch = "wasm32"))]
    if let Some(base) = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|p| p.to_owned()))
    {
        let services = api::Services {
            open_url: crate::ui::open_external,
            clipboard: crate::ui::kit::field::clipboard_text,
            copy: crate::ui::kit::field::set_clipboard_text,
        };
        for path in api::native::discover(&base) {
            // SAFETY: explicit local installation is required. Native modules have
            // the same privileges as the app and must use the matching Rust SDK.
            let desc = match unsafe { api::native::load(&path, services) } {
                Ok(d) => d,
                Err(e) => {
                    warn!("Skipping {}: {e}", path.display());
                    continue;
                }
            };
            if desc.id.is_empty()
                || list.0.iter().any(|m| m.desc.id == desc.id)
                || args.iter().any(|a| a == &format!("--no-{}", desc.id))
            {
                continue;
            }
            let instance = (desc.create)(args);
            info!("Loaded plugin {}", desc.name);
            list.0.push(Loaded {
                desc,
                instance,
                toggle: false,
                active: false,
            });
        }
    }
    list
}

#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn check(expected: &[String]) -> bool {
    let list = modules(&[]);
    let mut names: Vec<_> = list.0.iter().map(|m| m.desc.id).collect();
    names.sort_unstable();
    println!("Loaded: {names:?}");
    names
        .iter()
        .copied()
        .eq(expected.iter().map(|s| s.as_str()))
}

pub(super) fn install(app: &mut App) {
    let args = crate::game::args::raw_args();
    if args.iter().any(|a| a == "--no-plugins") {
        return;
    }
    let list = modules(&args);
    for m in &list.0 {
        launcher::register(app, m.desc.id, m.desc.name);
        if let Some(mut tr) = app.world_mut().get_resource_mut::<crate::ui::kit::Tr>() {
            for &(lang, labels) in m.desc.menu_labels {
                if let Err(e) = tr.loc.add_ftl(lang, m.desc.id, labels) {
                    warn!("Plugin labels: {e:?}");
                }
            }
        }
    }
    if list.0.is_empty() {
        return;
    }
    if list.0.iter().any(|m| m.desc.overlay) {
        app.init_resource::<overlay::Labels>()
            .add_systems(Startup, overlay::setup)
            .add_systems(Update, overlay::ensure_camera)
            .add_systems(
                PostUpdate,
                (overlay::update_mesh, overlay::update_labels)
                    .after(update)
                    .after(bevy::transform::TransformSystems::Propagate)
                    .before(bevy::ui::UiSystems::Prepare),
            );
    }
    app.insert_resource(list)
        .init_resource::<overlay::Frame>()
        .add_systems(Update, prepare)
        .add_systems(
            PostUpdate,
            update
                .after(bevy::transform::TransformSystems::Propagate)
                .before(bevy::ui::UiSystems::Prepare),
        )
        .add_systems(EguiPrimaryContextPass, draw.after(preferences::sync));
}

fn prepare(
    mut list: ResMut<Modules>,
    keys: Res<ButtonInput<KeyCode>>,
    settings: Option<Res<UiSettings>>,
    shown: Option<Res<Shown>>,
    mut loaded: Local<bool>,
) {
    let Some(settings) = settings else {
        return;
    };
    let init = !*loaded || settings.is_added();
    *loaded = true;
    for m in &mut list.0 {
        if init {
            if let Some(value) = settings
                .plugins
                .get(m.desc.id)
                .or_else(|| settings.extra.get(m.desc.id))
            {
                m.instance.settings(value);
            }
        }
        let hotkey = match m.desc.shortcut {
            Some(8) => KeyCode::F8,
            Some(9) => KeyCode::F9,
            Some(10) => KeyCode::F10,
            Some(11) => KeyCode::F11,
            Some(12) => KeyCode::F12,
            _ => continue,
        };
        if keys.just_pressed(hotkey)
            && shown
                .as_ref()
                .is_some_and(|s| s.view.is_some() && !s.loading)
        {
            m.toggle = true;
        }
    }
}

fn snapshot<'a>(
    st: Option<&'a Static>,
    s: Option<&'a Shown>,
    rig: Option<&Rig>,
    ui: &UiSettings,
    now: f64,
) -> Option<(api::Static<'a>, api::Shown<'a>)> {
    let (st, s) = (st?, s?);
    let view = s.view.as_ref()?;
    let mut marks = [None; 8];
    for mark in st.waymarks(view.phase) {
        if let Some(slot) = marks.get_mut(mark.index) {
            *slot = Some([mark.pos.x as f32, mark.pos.z as f32]);
        }
    }
    let st = api::Static {
        pack: &st.pack,
        defs: &st.defs,
        loc: &st.loc,
        lang: &st.lang,
        marks,
        seat_jobs: api::Jobs(Slot::ALL.map(|slot| st.seat_jobs.get(slot))),
    };
    let shown = api::Shown {
        view: Some(view),
        viewer: s
            .seat
            .or_else(|| rig.and_then(|r| r.follow))
            .unwrap_or(Slot::T1),
        party: ui.party_slots(s.seat),
        seat: s.seat,
        seat_nicks: &s.seat_nicks,
        run_id: s.run_id,
        seek_epoch: s.seek_epoch,
        events: &s.events,
        tick: s.tick,
        now,
    };
    Some((st, shown))
}

fn update(
    mut list: ResMut<Modules>,
    st: Option<Res<Static>>,
    shown: Option<Res<Shown>>,
    rig: Option<Res<Rig>>,
    ui: Option<Res<UiSettings>>,
    time: Res<Time>,
    outbox: Option<ResMut<crate::game::Outbox>>,
    mut frame: ResMut<overlay::Frame>,
) {
    let current = ui.as_deref().and_then(|ui| {
        snapshot(
            st.as_deref(),
            shown.as_deref(),
            rig.as_deref(),
            ui,
            time.elapsed_secs_f64(),
        )
    });
    let mut out = api::Output {
        signs: [0; 8],
        shapes: std::mem::take(&mut frame.shapes),
    };
    out.shapes.clear();
    for m in &mut list.0 {
        if let Some((st, s)) = &current {
            m.instance.update(st, s, &mut out);
            m.active = true;
        } else if m.active {
            m.instance.reset();
            m.active = false;
            m.toggle = false;
        }
    }
    frame.shapes = out.shapes;
    // the session shares them with everybody (`session_step`)
    if let Some(mut o) = outbox {
        if o.signs != out.signs {
            o.signs = out.signs;
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn draw(
    mut contexts: Query<&mut EguiContext, With<PrimaryEguiContext>>,
    mut list: ResMut<Modules>,
    st: Option<Res<Static>>,
    shown: Option<Res<Shown>>,
    rig: Option<Res<Rig>>,
    ui: Option<ResMut<UiSettings>>,
    dirty: Option<ResMut<Dirty>>,
    time: Res<Time>,
    mut icons: ResMut<Icons>,
    #[cfg(not(target_arch = "wasm32"))] mut game: Option<ResMut<crate::ui::icons::GameIcons>>,
    mut textures: ResMut<EguiUserTextures>,
    hidden: Option<Res<HudHidden>>,
    cam: Query<(&Camera, &GlobalTransform), With<GameCamera>>,
) {
    let (Ok(mut context), Some(mut ui)) = (contexts.single_mut(), ui) else {
        return;
    };
    if shown.as_ref().is_none_or(|s| s.loading) {
        return;
    }
    let now = time.elapsed_secs_f64();
    let Some((st, s)) = snapshot(st.as_deref(), shown.as_deref(), rig.as_deref(), &ui, now) else {
        return;
    };
    let ctx = context.get_mut();
    let hidden = ui.plugin_windows.hide_with_hud && hidden.is_some_and(|h| h.0);
    let project = |[x, y, z]: [f32; 3]| {
        let (camera, transform) = cam.single().ok()?;
        let p = camera
            .world_to_viewport_with_depth(transform, Vec3::new(x - 100., y, z - 100.))
            .ok()?;
        (p.z > 0.).then_some([p.x, p.y])
    };
    let mut image = |id| {
        let img = icons.plugin_icon(id);
        #[cfg(not(target_arch = "wasm32"))]
        let img = img.or_else(|| game.as_mut().and_then(|g| g.plugin_icon(id)));
        let img = img.or_else(|| icons.sign_stand_in(id));
        Some(textures.add_image(EguiTextureHandle::Weak(img?.id())))
    };
    let mut edited = false;
    for m in &mut list.0 {
        let mut frame = api::Draw {
            ctx,
            textures: api::plugin_ui::Textures(&mut image),
            project: &project,
            hidden,
            open: launcher::requested(ctx, m.desc.id),
            toggle: std::mem::take(&mut m.toggle),
        };
        if let Some(value) = m.instance.draw(&st, &s, &mut frame) {
            ui.extra.remove(m.desc.id);
            ui.plugins.insert(m.desc.id.to_owned(), value);
            edited = true;
        }
    }
    if edited {
        if let Some(mut d) = dirty {
            d.mark(now);
        }
    }
}
