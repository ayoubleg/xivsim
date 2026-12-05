//! Web only: the frame rate is lowered while the level loads (docs/tech/perf.md, "Rendu bridé pendant le chargement").
//!
//! The browser runs everything on one thread: at 50 frames a second the render and the systems take ~95 % of it, and the
//! decoding of the models, textures and animation files (which is also on that thread) waits for the gaps. While the
//! first level, the models and their animations are still loading, the update loop runs at [`LOAD_FRAME_MS`] instead
//! of every animation frame (the window still wakes at once on a click or a key, so the interface stays usable); once
//! everything has arrived the settings go back to the defaults and stay there for the rest of the fight.

use std::time::Duration;

use bevy::prelude::*;
use bevy::winit::{UpdateMode, WinitSettings};

use super::actors::Models;
use super::arena::ArenaState;
use super::Shown;

/// Time between two frames while the fight loads on the web, in ms. House value ("valeur maison"): measured in
/// docs/tech/perf.md (Edge 158, RTX 3090, P1 / P2 / P4, 2 passes each): the full load fell from the unthrottled time to
/// the one listed there, and the loading screen answered within one frame (100 ms) to a click.
const LOAD_FRAME_MS: u64 = 100;

/// Never throttle for longer than this after the first view (s), whatever the loaders say (a file that never answers).
const LOAD_MAX_SECS: f64 = 120.0;

/// The loaders must have been idle this long (s) before the frame rate comes back (a model asked a frame later is not a gap).
const LOAD_IDLE_SECS: f64 = 1.0;

/// `--no-pace`: the loaders are watched and `load_done` is marked, but the frame rate is left alone (measurement).
#[derive(Resource)]
struct MeasureOnly(bool);

#[derive(Default)]
struct Pace {
    saved: Option<WinitSettings>,
    /// real time of the first view of this fight
    since: Option<f64>,
    /// real time since which nothing is loading
    idle_since: Option<f64>,
    /// the load is over: nothing is throttled any more in this fight
    done: bool,
    throttled: bool,
}

pub fn register(app: &mut App, measure_only: bool) {
    app.insert_resource(MeasureOnly(measure_only)).add_systems(Update, pace);
}

fn pace(shown: Res<Shown>, models: Res<Models>, arena: Res<ArenaState>, real: Res<Time<Real>>, measure_only: Res<MeasureOnly>, mut winit: ResMut<WinitSettings>, mut p: Local<Pace>) {
    let now = real.elapsed_secs_f64();
    let want = if shown.view.is_none() {
        // outside a fight (menu, between two runs): the next fight starts afresh
        *p = Pace { throttled: p.throttled, saved: p.saved.take(), ..Default::default() };
        false
    } else {
        let since = *p.since.get_or_insert(now);
        let pending = models.pending() || arena.load_pending();
        if pending {
            p.idle_since = None;
        } else {
            p.idle_since.get_or_insert(now);
        }
        if p.idle_since.is_some_and(|t| now - t >= LOAD_IDLE_SECS) || now - since > LOAD_MAX_SECS {
            if !p.done {
                super::bench::mark("load_done");
                info!("XIVSIM_PACE load over after {:.1} s", now - since);
            }
            p.done = true;
        }
        !p.done
    };
    if want != p.throttled && !measure_only.0 {
        p.throttled = want;
        if want {
            // the app's own settings (on the web the default already caps the loop at 60 Hz): put back as they were
            p.saved = Some(winit.clone());
            let mode = UpdateMode::reactive_low_power(Duration::from_millis(LOAD_FRAME_MS));
            winit.focused_mode = mode;
            winit.unfocused_mode = mode;
        } else if let Some(s) = p.saved.take() {
            *winit = s;
        }
    }
}
