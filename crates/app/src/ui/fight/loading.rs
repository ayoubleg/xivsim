//! Loading screen of the browser build (docs/tech/web.md "Chargement"): a scrim with one kit panel (title, bar, count)
//! over the fight while the pack, the effect files, the models and the arena are still arriving. Native loads from a
//! folder and never shows it. The page shows its own progress (wasm download) before this one exists.

use bevy::prelude::*;
use xivsim_sim_core::TextArg;

use crate::game::actors::Models;
use crate::game::arena::ArenaState;
use crate::game::fx::FxState;
use crate::game::Shown;
use crate::ui::kit::widgets::BarFill;
use crate::ui::kit::{Kit, Look, Style};

/// Never kept longer than this (s): a file that never arrives must not hide the fight forever.
const GIVE_UP_S: f64 = 180.0;
/// The files must have stayed quiet this long (s) before the screen goes.
const QUIET_S: f64 = 0.6;

#[derive(Component)]
pub struct LoadingRoot;
#[derive(Component)]
pub struct LoadingFill;
#[derive(Component)]
pub struct LoadingCount;

pub fn spawn(mut kit: Kit) {
    if !cfg!(target_arch = "wasm32") {
        return;
    }
    let th = kit.theme.clone();
    let root = kit
        .commands
        .spawn((
            Node { position_type: PositionType::Absolute, width: percent(100), height: percent(100), align_items: AlignItems::Center, justify_content: JustifyContent::Center, ..default() },
            BackgroundColor(th.bg),
            GlobalZIndex(9_000),
            LoadingRoot,
        ))
        .id();
    let (_, body) = kit.panel(Some(root), Some("ui-loading-title"), Look::Modal, Node { width: px(340), max_width: percent(90), ..default() });
    let (_, fill) = kit.bar(body, false, 10.0);
    kit.commands.entity(fill).insert(LoadingFill);
    let count = kit.text(body, "", Style::Num, th.ink_2);
    kit.commands.entity(count).insert(LoadingCount);
}

#[allow(clippy::too_many_arguments)]
pub fn update(
    mut commands: Commands,
    time: Res<Time<Real>>,
    fx: Res<FxState>,
    models: Res<Models>,
    arena: Res<ArenaState>,
    shown: Res<Shown>,
    tr: Res<crate::ui::kit::Tr>,
    root: Query<Entity, With<LoadingRoot>>,
    mut fill: Query<&mut BarFill, With<LoadingFill>>,
    mut count: Query<&mut Text, With<LoadingCount>>,
    mut quiet_since: Local<Option<f64>>,
) {
    let Ok(root) = root.single() else { return };
    let now = time.elapsed_secs_f64();
    let (done, total) = fx.progress();
    let loading_models = models.states.values().filter(|s| matches!(s, crate::game::actors::ModelState::Loading)).count();
    let started = shown.view.is_some();
    let busy = !started || fx.busy() || loading_models > 0 || arena.busy();
    let frac = if total == 0 { 0.0 } else { done as f32 / total as f32 };
    for mut f in &mut fill {
        f.0 = frac;
    }
    for mut t in &mut count {
        t.0 = if !started { tr.t("ui-loading-pack") } else { tr.ta("ui-loading-files", vec![("done", TextArg::Int(done as i64)), ("total", TextArg::Int(total as i64))]) };
    }
    if busy {
        *quiet_since = None;
    } else if now - *quiet_since.get_or_insert(now) >= QUIET_S {
        commands.entity(root).despawn();
    }
    if now > GIVE_UP_S {
        commands.entity(root).despawn();
    }
}
