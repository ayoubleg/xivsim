//! Test hook for the effects' rebuild on a seek: `XIVSIM_FX_SEEK=<at s>:<to s>:<file.png>` asks the host (through the
//! outbox, like the Left / Right keys) to seek from phase time `at` back or forward to `to`, then captures `file.png`
//! 0.3 s of phase time after the landing. Comparing it with a plain run's `--shot <to + 0.3>` shows whether the state
//! effects were rebuilt as they stand at that time (docs/tech/vfx-in-fight.md section 4). `<file.png>:pause` pauses the run
//! just before the seek and captures a second of frames after the landing (a click on the timeline of a paused run).
//!
//! `XIVSIM_FX_DUMP=<file.txt>` writes, at the instant of that capture (or, without a seek test, once the phase time reaches
//! `XIVSIM_FX_DUMP_AT=<s>`), the visual state as lines of text: the live effects with their age, the decor's timelines and
//! level effects with their start, the clip each actor plays and its local time. Two runs that reach the same instant, one
//! by playing and one by a jump, must write the same lines up to a frame (`tools/seek_state.py`, the test of section 4).

use bevy::prelude::*;
use xivsim_render::VfxScene;
use xivsim_session::HostCtl;

use super::super::actors::animate::AnimRun;
use super::super::arena::ArenaState;
use super::super::{Outbox, Shown};
use super::FxState;

#[derive(Default)]
pub struct SeekTest {
    plan: Option<(f64, f64, String, bool)>,
    read: bool,
    /// seek sent at this epoch
    sent: Option<u32>,
    /// frames seen since the landing (a paused run's phase time does not move on)
    landed: u32,
    done: bool,
    dumped: bool,
}

/// The state of the shown frame as sorted lines (see the module doc).
fn state_lines(fx: &FxState, scene: &VfxScene, arena: Option<&ArenaState>, runs: &Query<&AnimRun>, now: f64) -> Vec<String> {
    let mut out = Vec::new();
    for l in &fx.live {
        let t = scene.world.rt.effect(l.id).map_or(f64::NAN, |e| e.t / super::FPS);
        let stem = l.path.rsplit('/').next().unwrap_or(&l.path);
        out.push(format!("effect {} {stem} {:?} age {t:.2}", l.kind, l.key));
    }
    if let Some(a) = arena {
        out.extend(a.dump_anim());
    }
    for r in runs.iter() {
        out.extend(r.dump(now));
    }
    out.sort();
    out
}

#[allow(clippy::too_many_arguments)]
pub fn seek_test(
    mut st: Local<SeekTest>,
    shown: Res<Shown>,
    mut outbox: ResMut<Outbox>,
    mut commands: Commands,
    fx: Res<FxState>,
    scene: Res<VfxScene>,
    arena: Option<Res<ArenaState>>,
    runs: Query<&AnimRun>,
) {
    if !st.read {
        st.read = true;
        st.plan = std::env::var("XIVSIM_FX_SEEK").ok().and_then(|s| {
            let mut it = s.splitn(3, ':');
            let at = it.next()?.parse().ok()?;
            let to = it.next()?.parse().ok()?;
            let rest = it.next()?;
            let (file, pause) = match rest.strip_suffix(":pause") {
                Some(f) => (f, true),
                None => (rest, false),
            };
            Some((at, to, file.to_string(), pause))
        });
    }
    let Some(v) = &shown.view else { return };
    let t = v.phase_tick as f64 / 60.0;
    let dump = |st: &mut SeekTest| {
        let Ok(file) = std::env::var("XIVSIM_FX_DUMP") else { return };
        st.dumped = true;
        let mut lines = vec![format!("phase_t {t:.3}")];
        lines.extend(state_lines(&fx, &scene, arena.as_deref(), &runs, t + shown.tick.fract() / 60.0));
        if let Err(e) = std::fs::write(&file, lines.join("\n") + "\n") {
            warn!("XIVSIM_FX_DUMP {file}: {e}");
        } else {
            info!("XIVSIM_FX_DUMP {file}: {} lines at phase t={t:.3}", lines.len());
        }
    };
    let Some((at, to, path, pause)) = st.plan.clone() else {
        // no seek test: the dump of a plain run
        if !st.dumped && std::env::var("XIVSIM_FX_DUMP_AT").ok().and_then(|s| s.parse::<f64>().ok()).is_some_and(|s| t >= s) {
            dump(&mut st);
        }
        return;
    };
    if st.done {
        return;
    }
    if st.sent.is_some_and(|e| shown.seek_epoch != e) {
        st.landed += 1;
    }
    match st.sent {
        None if t >= at => {
            // the view's session tick (`Shown::tick`), the unit of SeekTo
            let target = (shown.tick + (to - t) * 60.0).max(0.0) as u64;
            info!("XIVSIM_FX_SEEKTEST seek at phase t={t:.2} to t={to:.2} (tick {:.0} -> {target})", shown.tick);
            if pause {
                outbox.ctl.push(HostCtl::Pause);
            }
            outbox.ctl.push(HostCtl::SeekTo { tick: target });
            st.sent = Some(shown.seek_epoch);
        }
        // paused: the phase time stays where the seek put it; a second of frames lets the view settle
        Some(e) if shown.seek_epoch != e && ((pause && st.landed >= 60) || (!pause && ((t >= to + 0.3 && t < at) || (to > at && t >= to + 0.3)))) => {
            info!("XIVSIM_SHOT {path} phase_t={t:.3} (after the seek)");
            st.done = true;
            dump(&mut st);
            #[cfg(not(target_arch = "wasm32"))]
            {
                use bevy::render::view::screenshot::{save_to_disk, Screenshot};
                commands.spawn(Screenshot::primary_window()).observe(save_to_disk(path));
            }
            #[cfg(target_arch = "wasm32")]
            let _ = (&mut commands, path);
        }
        _ => {}
    }
}
