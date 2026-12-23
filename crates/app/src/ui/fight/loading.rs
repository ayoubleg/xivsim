//! Keep the pull at its chosen start until the phase is drawable. In particular,
//! finishing an XPK read says nothing about terrain shaders still compiling on DX12.

use bevy::prelude::*;
use xivsim_sim_core::TextArg;

use crate::game::actors::Models;
use crate::game::arena::ArenaState;
use crate::game::fx::FxState;
use crate::game::{Boot, LoadHold, Outbox, Shown};
use crate::ui::kit::widgets::BarFill;
use crate::ui::kit::{Kit, Look, Style};

/// Maximum wait for phase assets after the first playable view, in seconds.
const GIVE_UP_S: f64 = 180.0;
/// The files must have stayed quiet this long (s) before the screen goes.
const QUIET_S: f64 = if cfg!(target_arch = "wasm32") { 0.6 } else { 0.06 };

/// Fight schedules are rebuilt on entry, so this clock belongs to one fight, even on a long-lived page.
#[derive(Default)]
pub(super) struct LoadClock {
    first_view: Option<f64>,
    quiet_since: Option<f64>,
    peak_shaders: usize,
    progress: f32,
}

impl LoadClock {
    fn ready(&mut self, now: f64, started: bool, busy: bool) -> bool {
        // Before the session starts there is nobody to receive Resume. An archive download can itself take minutes.
        if !started {
            *self = Self::default();
            return false;
        }
        let elapsed = now - *self.first_view.get_or_insert(now);
        if busy {
            self.quiet_since = None;
        }
        elapsed >= GIVE_UP_S || (!busy && now - *self.quiet_since.get_or_insert(now) >= QUIET_S)
    }
}

#[derive(Component)]
pub struct LoadingRoot;
#[derive(Component)]
pub struct LoadingFill;
#[derive(Component)]
pub struct LoadingCount;

pub fn spawn(mut kit: Kit, opts: Res<crate::game::Opts>) {
    if !cfg!(target_arch = "wasm32") && opts.0.net.is_some() {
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
    let (_, body) = kit.panel(Some(root), Some("ui-loading-title"), Look::Modal, Node { width: px(408), max_width: percent(90), ..default() });
    let (_, fill) = kit.bar(body, false, 10.0);
    kit.commands.entity(fill).insert(LoadingFill);
    let count = kit.text(body, "", Style::Num, th.ink_2);
    kit.commands.entity(count).insert(LoadingCount);
}

#[allow(clippy::too_many_arguments)]
pub(super) fn update(
    mut commands: Commands,
    time: Res<Time<Real>>,
    fx: Res<FxState>,
    (models, looks): (Res<Models>, Option<Res<crate::game::skinshare::SeatLooks>>),
    arena: Res<ArenaState>,
    shown: Res<Shown>,
    scene: Res<xivsim_render::VfxScene>,
    boot: Res<Boot>,
    mut hold: ResMut<LoadHold>,
    mut outbox: ResMut<Outbox>,
    tr: Res<crate::ui::kit::Tr>,
    root: Query<Entity, With<LoadingRoot>>,
    mut fill: Query<&mut BarFill, With<LoadingFill>>,
    mut count: Query<&mut Text, With<LoadingCount>>,
    mut clock: Local<LoadClock>,
) {
    let panel = root.single().ok();
    if panel.is_none() && !hold.0 {
        return;
    }
    if boot.error.is_some() || matches!(shown.stage, Some(crate::game::solo::Stage::Failed(_))) {
        // Let the game overlay show the error, even if a view will never arrive.
        hold.0 = false;
        if let Some(root) = panel {
            commands.entity(root).despawn();
        }
        return;
    }
    let now = time.elapsed_secs_f64();
    let (done, total) = fx.progress();
    let native = !cfg!(target_arch = "wasm32");
    let loading_models = models.states.values().any(|s| matches!(s, crate::game::actors::ModelState::Loading))
        || (native && (looks.is_some_and(|l| l.party_pending()) || models.anims.reading()));
    let started = shown.view.is_some();
    // the archives come whole before the fight (page side, web/xpkstore.js), then the files of the phase are prepared
    let dl = crate::game::webio::dl_state();
    let shaders = if native { scene.pending_pipelines() } else { None };
    let busy = dl.active || fx.busy() || scene.world.has_uploads() || loading_models || arena.busy()
        || shaders.is_some() || shown.time.as_ref().is_some_and(|t| t.seeking);
    if clock.ready(now, started, busy) {
        if let Some(root) = panel {
            commands.entity(root).despawn();
        }
        if hold.release(&mut outbox) {
            if busy {
                warn!("XIVSIM_LOADING timeout after {GIVE_UP_S}s, arena {} models {loading_models} effects {done}/{total} shaders {shaders:?}", arena.busy());
            }
            crate::game::bench::mark("fight_ready");
            info!("XIVSIM_LOADING {} at phase tick {} ({:.3}s after first view)", if busy { "timeout" } else { "ready" },
                shown.view.as_ref().map_or(0, |v| v.phase_tick), now - clock.first_view.unwrap_or(now));
        }
        return;
    }
    if panel.is_none() {
        return;
    }
    let frac = if !started && dl.total > 0 {
        dl.done as f32 / dl.total as f32
    } else if total == 0 {
        0.0
    } else {
        done as f32 / total as f32
    };
    // On desktop the last part is the GPU queue. Completing the file reads
    // should not leave a full progress bar while the floor is still compiling.
    let frac = if native && started {
        let pending = shaders.unwrap_or(0);
        clock.peak_shaders = clock.peak_shaders.max(pending);
        let files = if fx.busy() { frac } else { 1.0 };
        let mut progress = files * 0.6;
        if !arena.busy() && !loading_models && !fx.busy() && !scene.world.has_uploads() {
            progress += 0.4 * (1.0 - pending as f32 / clock.peak_shaders.max(1) as f32);
        }
        clock.progress = clock.progress.max(if busy { progress.min(0.98) } else { progress });
        clock.progress
    } else {
        frac
    };
    for mut f in &mut fill {
        f.0 = frac;
    }
    const MB: f64 = 1_048_576.0;
    let mut text = if dl.active && dl.verify {
        tr.t("ui-loading-verify")
    } else if dl.active {
        tr.ta("ui-loading-download", vec![("done", TextArg::Int((dl.done as f64 / MB) as i64)), ("total", TextArg::Int((dl.total as f64 / MB).ceil() as i64))])
    } else if !started && (native || dl.any) {
        tr.t("ui-loading-prepare")
    } else if !started {
        tr.t("ui-loading-pack")
    } else if native && arena.busy() {
        tr.t("ui-loading-arena")
    } else if native && loading_models {
        tr.t("ui-loading-characters")
    } else if native && fx.busy() && total > 0 {
        tr.ta("ui-loading-effects", vec![("done", TextArg::Int(done as i64)), ("total", TextArg::Int(total as i64))])
    } else if let Some(n) = shaders.filter(|&n| n > 0) {
        tr.ta("ui-loading-shaders", vec![("count", TextArg::Int(n as i64))])
    } else if native {
        tr.t("ui-loading-graphics")
    } else {
        tr.ta("ui-loading-files", vec![("done", TextArg::Int(done as i64)), ("total", TextArg::Int(total as i64))])
    };
    // storage refused or full: said once the download is done, the pack is then only in memory for this visit
    if dl.any && !dl.persisted && !dl.active {
        text = format!("{text}\n{}", tr.t("ui-loading-nocache"));
    }
    for mut t in &mut count {
        if t.0 != text {
            t.0 = text.clone();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn waiting_in_the_lobby_or_downloading_does_not_consume_the_phase_timeout() {
        let mut clock = LoadClock::default();
        assert!(!clock.ready(600.0, false, false));
        assert!(!clock.ready(900.0, false, true));
        assert!(!clock.ready(901.0, true, true));
        assert!(!clock.ready(900.0 + GIVE_UP_S, true, true));
        assert!(clock.ready(901.0 + GIVE_UP_S, true, true));
    }

    #[test]
    fn an_upload_or_a_lost_view_restarts_the_quiet_period() {
        let mut clock = LoadClock::default();
        assert!(!clock.ready(0.0, true, false));
        assert!(!clock.ready(0.4, true, true));
        assert!(!clock.ready(0.8, true, false));
        assert!(!clock.ready(0.9, false, false));
        assert!(!clock.ready(1.6, true, false));
        assert!(clock.ready(2.3, true, false));
    }

    #[test]
    fn only_a_held_session_resumes_and_only_once_even_without_a_panel() {
        let mut outbox = Outbox::default();
        let mut guest = LoadHold::default();
        assert!(!guest.release(&mut outbox));
        let mut host = LoadHold(true);
        assert!(host.release(&mut outbox));
        assert!(!host.release(&mut outbox));
        assert!(matches!(outbox.ctl.as_slice(), [xivsim_session::HostCtl::Resume]));
    }

    // Exercise the actual Bevy system with no panel and an already old page. Use the same memory transport as
    // the browser in solo mode, with an unseated spectator and all eight bots.
    #[test]
    #[cfg(not(target_arch = "wasm32"))]
    fn a_held_solo_fight_starts_at_tick_zero_without_a_hud() {
        use crate::game::{load, solo::Solo};
        use std::{sync::Arc, time::Duration};
        use xivsim_session::RunRequest;
        use xivsim_sim_core::RunMode;

        let Ok(pack) = load::load_native(concat!(env!("CARGO_MANIFEST_DIR"), "/../../packs/tea")) else { return };
        let mut req = RunRequest::new("tea", RunMode::FullPull, "lpdu");
        req.seed = Some(0);
        let mut solo = Solo::new(Arc::new(pack), req, None, (1, 1), 0.0);
        solo.hold_start = true;
        for i in 1..=120 {
            solo.poll(i as f64 / 60.0);
        }
        assert!(solo.client.time().unwrap().paused);
        assert_eq!(solo.client.latest_view().unwrap().phase_tick, 0);

        let mut app = App::new();
        app.init_resource::<Time<Real>>()
            .init_resource::<FxState>()
            .init_resource::<Models>()
            .init_resource::<ArenaState>()
            .init_resource::<Shown>()
            .init_resource::<xivsim_render::VfxScene>()
            .init_resource::<Boot>()
            .insert_resource(LoadHold(true))
            .init_resource::<Outbox>()
            .insert_resource(crate::ui::kit::Tr::new("en"))
            .add_systems(Update, update);
        app.world_mut().resource_mut::<Time<Real>>().advance_by(Duration::from_secs(600));
        app.update();
        assert!(app.world().resource::<LoadHold>().0);
        app.world_mut().resource_mut::<Shown>().view = solo.client.latest_view().cloned();
        // The render schedule normally drains the fallback cube before the first quiet frame.
        app.world_mut().resource_mut::<xivsim_render::VfxScene>().world.take_uploads();
        app.update();
        assert!(app.world().resource::<Outbox>().ctl.is_empty());
        app.world_mut().resource_mut::<Time<Real>>().advance_by(Duration::from_secs(1));
        app.update();
        app.update();
        let mut outbox = app.world_mut().resource_mut::<Outbox>();
        assert!(matches!(outbox.ctl.as_slice(), [xivsim_session::HostCtl::Resume]));
        solo.client.host_ctl(outbox.ctl.pop().unwrap());
        for i in 121..=180 {
            solo.poll(i as f64 / 60.0);
        }
        assert!(solo.client.latest_view().unwrap().phase_tick > 0);
    }
}
