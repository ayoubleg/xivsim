//! The only input of the world (01 §6).

use serde::{Deserialize, Serialize};

use crate::types::{EntityRef, Pilot, Slot, Vec2};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PlayerCommand {
    pub slot: Slot,
    pub kind: CommandKind,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum CommandKind {
    /// Held movement input in WORLD space (the client resolves the camera). Zero = stop. Persists until changed.
    Move { dir: Vec2 },
    /// Model facing, compass deg (the model follows the camera, PMC:196-204).
    Face { bearing: f64 },
    /// PMC:172-177
    Jump,
    /// The seat's Sprint action (R7: `World::use_action`, its status and recast; x1.25, PMC:287-300)
    Sprint,
    /// The seat's anti-knockback action: Arm's Length or Surecast by job (R7: `World::use_action`; PMC:278-284)
    ArmsLength,
    /// Any player action of the pack by its game Action id (R7, pack.toml [[action]]): same path as a bot's
    /// `use_action`. `target`: the player's current target (R26, Provoke on an explicit NPC); absent = the old default.
    UseAction {
        action: u32,
        #[serde(default)]
        target: Option<EntityRef>,
    },
    /// 15 sim = 6.52 y forward in 0.5 s (PMC:268-275)
    Dash { bearing: f64 },
    /// Who drives the slot. Issued by the session (join, leave, bot fill), never by a client directly.
    SetPilot(Pilot),
    /// Ground coordinates are committed by the click. No target is looked up at resolution.
    UseGroundAction { action: u32, pos: Vec2 },
    /// An equipped job, restricted to this seat's pack-defined kits. No appearance bytes.
    SetJob(Option<u8>),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct InputState {
    pub dir: Vec2,
    pub jump_queued: bool,
}

impl CommandKind {
    /// Sanitizing (01 §6): non-finite values -> None (command ignored); `Move.dir` clamped to |dir| <= 1;
    /// bearings taken modulo 360.
    pub fn sanitized(&self) -> Option<CommandKind> {
        match self {
            CommandKind::Move { dir } => {
                if !dir.is_finite() {
                    return None;
                }
                let l = dir.length();
                let dir = if l > 1.0 { *dir / l } else { *dir };
                Some(CommandKind::Move { dir })
            }
            CommandKind::Face { bearing } => {
                if !bearing.is_finite() {
                    return None;
                }
                Some(CommandKind::Face { bearing: crate::geom::fposmod(*bearing, 360.0) })
            }
            CommandKind::Dash { bearing } => {
                if !bearing.is_finite() {
                    return None;
                }
                Some(CommandKind::Dash { bearing: crate::geom::fposmod(*bearing, 360.0) })
            }
            CommandKind::UseGroundAction { pos, .. } if !pos.is_finite() => None,
            other => Some(other.clone()),
        }
    }
}
