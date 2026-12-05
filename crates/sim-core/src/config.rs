//! Configuration of one run (01 §13.4).

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use crate::defs::{ChoiceSetting, OptionValue};
use crate::types::{Pilot, Slot};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RunConfig {
    pub mode: RunMode,
    /// "lpdu"
    pub strat: String,
    pub seed: u64,
    pub choices: BTreeMap<String, ChoiceSetting>,
    pub pilots: [Pilot; 8],
    /// "your" slot for player-dependent choices
    pub focus: Slot,
    /// party-list order read by party_order() (P1:679) ; default = seat order (saved_variables.gd:42) ;
    /// fixed at RunStarted
    pub party_order: [Slot; 8],
    /// FailRule::enabled toggles
    pub rule_overrides: BTreeMap<String, bool>,
    /// replaces --debug-p1 etc. (SPEC §9.2)
    pub debug_tags: BTreeSet<String>,
    /// R9: the values of the pack's own options (`RunDefs::options`) set by the user; an option left out takes its
    /// declared default
    #[serde(default)]
    pub options: BTreeMap<String, OptionValue>,
    /// R10 / R12 practice settings of the session host: a party seat that would die stays alive (the fail / death is
    /// still recorded, counted and journaled; see `World::kill`). `immortal_players` covers the seats piloted by a
    /// human, `immortal_bots` the seats on a bot; a seat follows the setting of its pilot at the moment it would die.
    /// Never NPCs. Off = today's behaviour.
    #[serde(default, alias = "immortal")]
    pub immortal_players: bool,
    #[serde(default)]
    pub immortal_bots: bool,
}

impl RunConfig {
    /// Every seat on bots (Godot `--spectate`), seed 1 (oracle default), default choices, seat order.
    pub fn new(mode: RunMode, strat: impl Into<String>) -> RunConfig {
        RunConfig {
            mode,
            strat: strat.into(),
            seed: 1,
            choices: BTreeMap::new(),
            pilots: [Pilot::Bot; 8],
            focus: Slot::T1,
            party_order: Slot::ALL,
            rule_overrides: BTreeMap::new(),
            debug_tags: BTreeSet::new(),
            options: BTreeMap::new(),
            immortal_players: false,
            immortal_bots: false,
        }
    }

    /// R12: the prevented-deaths setting that applies to a seat with this pilot.
    pub fn immortal_for(&self, pilot: Pilot) -> bool {
        match pilot {
            Pilot::Human => self.immortal_players,
            Pilot::Bot => self.immortal_bots,
        }
    }

    /// R12: either setting is on.
    pub fn any_immortal(&self) -> bool {
        self.immortal_players || self.immortal_bots
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum RunMode {
    /// --phase=N --mech=M
    Mechanic { phase: String, mechanic: String },
    /// --phase=N [--start=K]
    Phase { phase: String, start: String },
    /// --full-pull
    FullPull,
}
