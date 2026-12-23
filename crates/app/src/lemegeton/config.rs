//! Portable settings shared by native and web clients. The optional catalog is
//! derived from Lemegeton (MIT, see LICENSE) and is never part of a replay.
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub const SIGNS: [&str; 21] = [
    "None",
    "Attack 1",
    "Attack 2",
    "Attack 3",
    "Attack 4",
    "Attack 5",
    "Bind 1",
    "Bind 2",
    "Bind 3",
    "Ignore 1",
    "Ignore 2",
    "Square",
    "Circle",
    "Plus",
    "Triangle",
    "Attack 6",
    "Attack 7",
    "Attack 8",
    "Attack next",
    "Bind next",
    "Ignore next",
];
pub const SIGN_ORDER: [u8; 21] = [0, 1, 2, 3, 4, 5, 15, 16, 17, 18, 6, 7, 8, 19, 9, 10, 20, 11, 12, 13, 14];
pub const JOBS: [(&str, u32); 21] = [
    ("PLD", 19),
    ("WAR", 21),
    ("DRK", 32),
    ("GNB", 37),
    ("WHM", 24),
    ("SCH", 28),
    ("AST", 33),
    ("SGE", 40),
    ("MNK", 20),
    ("DRG", 22),
    ("NIN", 30),
    ("SAM", 34),
    ("RPR", 39),
    ("VPR", 41),
    ("BRD", 23),
    ("MCH", 31),
    ("DNC", 38),
    ("BLM", 25),
    ("PCT", 42),
    ("SMN", 27),
    ("RDM", 35),
];
pub const ROLES: [&str; 5] = ["Tank", "Healer", "Melee", "Ranged", "Caster"];
pub const DIRECTIONS: [&str; 8] = ["N", "NE", "E", "SE", "S", "SW", "W", "NW"];
pub const PRIORITIES: [(&str, &str); 10] = [
    ("PartyListOrder", "Party list order"),
    ("PartyListCustom", "Custom party list order"),
    ("Alphabetic", "Alphabetical order"),
    ("Trinity", "Trinity"),
    ("Role", "Role"),
    ("Job", "Job"),
    ("CongaX", "Conga line, west to east"),
    ("CongaY", "Conga line, north to south"),
    ("Player", "Player name"),
    ("Clockspots", "Clock positions"),
];

#[derive(Debug, Deserialize, Clone)]
pub struct Catalog {
    pub version: String,
    pub modules: Vec<Module>,
}

#[derive(Debug, Deserialize, Clone)]
pub struct Module {
    pub id: String,
    pub fight: String,
    pub name: String,
    pub priority: String,
    pub fields: Vec<Field>,
    pub presets: BTreeMap<String, Vec<u8>>,
}

#[derive(Debug, Deserialize, Clone)]
pub struct Field {
    pub id: String,
    pub label: String,
    pub sign: u8,
}

impl Catalog {
    pub fn find(&self, id: &str) -> Option<&Module> {
        self.modules.iter().find(|m| m.id == id)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct ModuleConfig {
    pub enabled: bool,
    pub only_me: bool,
    pub soft: bool,
    pub inherit: bool,
    pub delays: [f32; 4],
    pub preset: String,
    pub custom: BTreeMap<String, Vec<u8>>,
    pub signs: Vec<u8>,
    pub priority: String,
    pub reverse: bool,
    pub start: usize,
    pub orders: BTreeMap<String, Vec<String>>,
}

const DELAYS: [f32; 4] = [0.3, 0.7, 0.1, 0.3];

impl Default for ModuleConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            only_me: false,
            soft: false,
            inherit: true,
            delays: DELAYS,
            preset: String::new(),
            custom: BTreeMap::new(),
            signs: Vec::new(),
            priority: String::new(),
            reverse: false,
            start: 0,
            orders: BTreeMap::new(),
        }
    }
}

impl ModuleConfig {
    pub fn new(module: &Module) -> Self {
        let mut cfg = Self {
            priority: module.priority.clone(),
            signs: module.fields.iter().map(|f| f.sign).collect(),
            ..Self::default()
        };
        if module.id == "WrothAM" {
            cfg.select(module, "LPDU");
            cfg.orders.insert(
                "Role".into(),
                ["Tank", "Healer", "Ranged", "Caster", "Melee"].map(String::from).to_vec(),
            );
        }
        cfg
    }

    pub fn select(&mut self, module: &Module, name: &str) {
        if let Some(signs) = module.presets.get(name).or_else(|| self.custom.get(name)) {
            if signs.len() == module.fields.len() {
                self.signs.clone_from(signs);
            }
        }
        self.preset = name.to_string();
    }

    pub fn set_sign(&mut self, index: usize, sign: u8) {
        let Some(&old) = self.signs.get(index) else { return };
        if sign as usize >= SIGNS.len() {
            return;
        }
        if (1..=17).contains(&sign) {
            if let Some(other) = self.signs.iter().position(|&s| s == sign) {
                self.signs[other] = old;
            }
        }
        self.signs[index] = sign;
        self.preset.clear();
    }

    pub fn order(&self) -> Vec<String> {
        if let Some(order) = self.orders.get(&self.priority) {
            return order.clone();
        }
        match self.priority.as_str() {
            "Role" => ROLES.map(String::from).to_vec(),
            "Trinity" => ["Tank", "Healer", "DPS"].map(String::from).to_vec(),
            "PartyListCustom" => (1..=8).map(|i| i.to_string()).collect(),
            "Job" => JOBS.map(|(key, _)| key.to_string()).to_vec(),
            _ => Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub shortcut: bool,
    pub icon_pos: Option<[f32; 2]>,
    pub scale: u16,
    pub pos: Option<[f32; 2]>,
    pub size: [f32; 2],
    pub automarkers: bool,
    pub overlays: bool,
    pub advanced: bool,
    pub enabled: bool,
    pub dsr: bool,
    pub tea: bool,
    pub delays: [f32; 4],
    pub modules: BTreeMap<String, ModuleConfig>,
    pub soft: bool,
    pub tint: [f32; 4],
    pub bounce: bool,
    pub blink: bool,
    pub marker_scale: f32,
    pub offset: [f32; 5],
    pub area: [f32; 4],
    pub padding: f32,
    pub bg: [f32; 4],
}

impl Default for Config {
    fn default() -> Self {
        Self {
            shortcut: true,
            icon_pos: None,
            scale: 100,
            pos: None,
            size: [1218., 1440.],
            automarkers: true,
            overlays: false,
            advanced: false,
            enabled: true,
            dsr: false,
            tea: false,
            delays: DELAYS,
            modules: BTreeMap::new(),
            soft: false,
            tint: [1.; 4],
            bounce: true,
            blink: false,
            marker_scale: 1.,
            offset: [0., 2., 0., 0., 0.],
            area: [25., 565., 298., 230.],
            padding: 5.,
            bg: [0., 0., 0., 0.3],
        }
    }
}

impl Config {
    pub fn active(&self, fight: &str) -> bool {
        self.enabled
            && match fight {
                "dsr" => self.dsr,
                "tea" => self.tea,
                _ => false,
            }
    }
    pub fn prepare(&mut self, catalog: &Catalog) {
        for def in &catalog.modules {
            let m = self.modules.entry(def.id.clone()).or_insert_with(|| ModuleConfig::new(def));
            if m.signs.len() != def.fields.len() || m.signs.iter().any(|&v| v as usize >= SIGNS.len()) {
                m.signs = def.fields.iter().map(|f| f.sign).collect();
            }
            if !def.priority.is_empty() && !PRIORITIES.iter().any(|(id, _)| *id == m.priority) {
                m.priority.clone_from(&def.priority);
            }
            m.custom.retain(|name, values| {
                !name.is_empty()
                    && !def.presets.contains_key(name)
                    && values.len() == def.fields.len()
                    && values.iter().all(|&s| usize::from(s) < SIGNS.len())
            });
            if !m.preset.is_empty() && !def.presets.contains_key(&m.preset) && !m.custom.contains_key(&m.preset) {
                m.preset.clear();
            }
            if !m.preset.is_empty() {
                let name = m.preset.clone();
                m.select(def, &name);
            }
            m.start %= 8;
        }
    }
    pub fn enable_all(&mut self, catalog: &Catalog, fight: &str, on: bool) {
        if on {
            self.enabled = true;
            self.automarkers = true;
            self.overlays = true;
            if fight == "dsr" {
                self.dsr = true
            } else {
                self.tea = true
            }
        }
        for def in catalog.modules.iter().filter(|d| d.fight == fight) {
            if let Some(m) = self.modules.get_mut(&def.id) {
                m.enabled = on;
            }
        }
    }
}
