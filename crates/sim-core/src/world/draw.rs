//! Telegraphs and bait previews: visual only, never read by a rule (01 §10.1-10.2).

use crate::script::ScriptCall;
use crate::world::{BaitPreview, Shape, Telegraph, World};
use crate::TICK_HZ;

/// `show_*` default life (SEQ:827, SEQ:833, SEQ:843 `life := 0.6`).
pub const DEFAULT_LIFE: f64 = 0.6;
/// `AOE_COLOR` (SEQ:687) as a theme key.
pub const DEFAULT_COLOR: &str = "aoe";
/// `BAIT_COLOR` (SEQ:749) as a theme key.
pub const BAIT_COLOR: &str = "bait";
/// Flashes shorter than this are snapshot indicators (SEQ:821 `SNAPSHOT_FLASH_MAX_S := 1.0`).
pub const SNAPSHOT_FLASH_MAX_S: f64 = 1.0;

fn ticks(secs: f64) -> u64 {
    (secs * TICK_HZ as f64).round().max(0.0) as u64
}

impl World {
    /// `show_circle` / `show_cone` / `show_rect` (SEQ:827-850): the world keeps every telegraph, the viewer decides
    /// to hide flashes (SEQ:823-824 reads a display setting). Returns the telegraph id.
    pub fn show(&mut self, shape: Shape, origin: crate::types::Vec2, bearing: f64, life_s: f64, color: &str,
        standin_of: Option<String>) -> u64 {
        let seq = self.next_seq();
        let owner = self.owner();
        let spawned_tick = self.clock.phase_tick;
        self.telegraphs.push(Telegraph {
            seq,
            shape,
            origin,
            bearing,
            spawned_tick,
            life_s,
            color: color.to_string(),
            flash: life_s < SNAPSHOT_FLASH_MAX_S,
            standin_of,
            owner,
        });
        seq
    }

    /// `bait_circle` / `bait_cone` (SEQ:753-763): `pick` (and `origin` for a cone) are called every tick at step 7.
    pub fn bait(&mut self, shape: Shape, duration_s: f64, pick: ScriptCall, origin: Option<ScriptCall>, color: &str)
        -> u64 {
        let seq = self.next_seq();
        let owner = self.owner();
        let start_tick = self.clock.phase_tick;
        self.baits.push(BaitPreview {
            seq,
            shape,
            duration_s,
            start_tick,
            pick,
            origin,
            color: color.to_string(),
            owner,
            last_pick: None,
            last_origin: None,
        });
        seq
    }

    /// Step 6: telegraphs whose life is over are removed.
    pub(crate) fn expire_telegraphs(&mut self) {
        let now = self.clock.phase_tick;
        self.telegraphs.retain(|t| now < t.spawned_tick + ticks(t.life_s));
    }

    /// Step 7 (before the previews are refreshed): previews whose duration is over are removed. The duration only
    /// elapses while the world advances (SEQ:779-780).
    pub(crate) fn expire_baits(&mut self) {
        let now = self.clock.phase_tick;
        self.baits.retain(|b| now < b.start_tick + ticks(b.duration_s));
    }
}
