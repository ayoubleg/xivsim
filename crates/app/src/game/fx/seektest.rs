//! Test hook for the effects' rebuild on a seek: `XIVSIM_FX_SEEK=<at s>:<to s>:<file.png>` asks the host (through the
//! outbox, like the Left / Right keys) to seek from phase time `at` back or forward to `to`, then captures `file.png`
//! 0.3 s of phase time after the landing. Comparing it with a plain run's `--shot <to + 0.3>` shows whether the state
//! effects were rebuilt as they stand at that time (docs/tech/vfx-in-fight.md section 5).

use bevy::prelude::*;
use xivsim_session::HostCtl;

use super::super::{Outbox, Shown};

#[derive(Default)]
pub struct SeekTest {
    plan: Option<(f64, f64, String)>,
    read: bool,
    /// seek sent at this epoch
    sent: Option<u32>,
    done: bool,
}

pub fn seek_test(mut st: Local<SeekTest>, shown: Res<Shown>, mut outbox: ResMut<Outbox>, mut commands: Commands) {
    if !st.read {
        st.read = true;
        st.plan = std::env::var("XIVSIM_FX_SEEK").ok().and_then(|s| {
            let mut it = s.splitn(3, ':');
            let at = it.next()?.parse().ok()?;
            let to = it.next()?.parse().ok()?;
            Some((at, to, it.next()?.to_string()))
        });
    }
    let (Some((at, to, path)), false) = (st.plan.clone(), st.done) else { return };
    let Some(v) = &shown.view else { return };
    let t = v.phase_tick as f64 / 60.0;
    match st.sent {
        None if t >= at => {
            // the view's session tick (`Shown::tick`), the unit of SeekTo
            let target = (shown.tick + (to - t) * 60.0).max(0.0) as u64;
            info!("XIVSIM_FX_SEEKTEST seek at phase t={t:.2} to t={to:.2} (tick {:.0} -> {target})", shown.tick);
            outbox.ctl.push(HostCtl::SeekTo { tick: target });
            st.sent = Some(shown.seek_epoch);
        }
        Some(e) if shown.seek_epoch != e && t >= to + 0.3 && t < at => {
            info!("XIVSIM_SHOT {path} phase_t={t:.3} (after the seek)");
            st.done = true;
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
