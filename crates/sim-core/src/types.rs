//! Basic value types shared by the whole crate (01 §5, 06 §2).

use std::collections::BTreeMap;
use std::ops::{Add, AddAssign, Div, Mul, Neg, Sub, SubAssign};

use serde::{Deserialize, Serialize};

// ---------------------------------------------------------------------------------------------------------------------
// Seats
// ---------------------------------------------------------------------------------------------------------------------

/// Party seat, in `Global.ROLE_KEYS` order (G:16-34, oracle README "joueurs").
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum Slot {
    T1,
    T2,
    H1,
    H2,
    M1,
    M2,
    R1,
    R2,
}

impl Slot {
    pub const ALL: [Slot; 8] = [Slot::T1, Slot::T2, Slot::H1, Slot::H2, Slot::M1, Slot::M2, Slot::R1, Slot::R2];

    /// 0..8, ROLE_KEYS order.
    pub fn index(self) -> usize {
        self as usize
    }

    pub fn from_index(i: usize) -> Option<Slot> {
        Slot::ALL.get(i).copied()
    }

    /// "t1".."r2": journal ids and script role keys (REC:94-96).
    pub fn key(self) -> &'static str {
        match self {
            Slot::T1 => "t1",
            Slot::T2 => "t2",
            Slot::H1 => "h1",
            Slot::H2 => "h2",
            Slot::M1 => "m1",
            Slot::M2 => "m2",
            Slot::R1 => "r1",
            Slot::R2 => "r2",
        }
    }

    pub fn from_key(key: &str) -> Option<Slot> {
        Slot::ALL.iter().copied().find(|s| s.key() == key)
    }
}

/// Who drives a seat (01 §5.1). Godot spectate mode = every seat on `Bot`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Pilot {
    Bot,
    Human,
}

// ---------------------------------------------------------------------------------------------------------------------
// Vec2 (ground plane, yalms, game coordinates: x east, z south)
// ---------------------------------------------------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Vec2 {
    pub x: f64,
    pub z: f64,
}

impl Vec2 {
    pub const ZERO: Vec2 = Vec2 { x: 0.0, z: 0.0 };

    pub const fn new(x: f64, z: f64) -> Vec2 {
        Vec2 { x, z }
    }

    pub fn length(self) -> f64 {
        (self.x * self.x + self.z * self.z).sqrt()
    }

    pub fn length_squared(self) -> f64 {
        self.x * self.x + self.z * self.z
    }

    pub fn dot(self, o: Vec2) -> f64 {
        self.x * o.x + self.z * o.z
    }

    pub fn distance(self, o: Vec2) -> f64 {
        (self - o).length()
    }

    pub fn distance_squared(self, o: Vec2) -> f64 {
        (self - o).length_squared()
    }

    /// Godot `Vector2.normalized()`: zero stays zero.
    pub fn normalized(self) -> Vec2 {
        let l = self.length();
        if l == 0.0 {
            Vec2::ZERO
        } else {
            Vec2::new(self.x / l, self.z / l)
        }
    }

    /// Godot `Vector2.angle()` = atan2(y, x) with y = z (radians, sim frame).
    pub fn angle(self) -> f64 {
        self.z.atan2(self.x)
    }

    /// Godot `Vector2.from_angle(a)` = (cos a, sin a).
    pub fn from_angle(a: f64) -> Vec2 {
        Vec2::new(a.cos(), a.sin())
    }

    /// Godot `Vector2.rotated(rad)`: x' = x cos - z sin, z' = x sin + z cos (SEQ:671-673).
    pub fn rotated(self, rad: f64) -> Vec2 {
        let (s, c) = rad.sin_cos();
        Vec2::new(self.x * c - self.z * s, self.x * s + self.z * c)
    }

    /// Godot `lerp`.
    pub fn lerp(self, to: Vec2, w: f64) -> Vec2 {
        Vec2::new(self.x + (to.x - self.x) * w, self.z + (to.z - self.z) * w)
    }

    pub fn is_finite(self) -> bool {
        self.x.is_finite() && self.z.is_finite()
    }
}

impl Add for Vec2 {
    type Output = Vec2;
    fn add(self, o: Vec2) -> Vec2 {
        Vec2::new(self.x + o.x, self.z + o.z)
    }
}
impl AddAssign for Vec2 {
    fn add_assign(&mut self, o: Vec2) {
        self.x += o.x;
        self.z += o.z;
    }
}
impl Sub for Vec2 {
    type Output = Vec2;
    fn sub(self, o: Vec2) -> Vec2 {
        Vec2::new(self.x - o.x, self.z - o.z)
    }
}
impl SubAssign for Vec2 {
    fn sub_assign(&mut self, o: Vec2) {
        self.x -= o.x;
        self.z -= o.z;
    }
}
impl Mul<f64> for Vec2 {
    type Output = Vec2;
    fn mul(self, k: f64) -> Vec2 {
        Vec2::new(self.x * k, self.z * k)
    }
}
impl Div<f64> for Vec2 {
    type Output = Vec2;
    fn div(self, k: f64) -> Vec2 {
        Vec2::new(self.x / k, self.z / k)
    }
}
impl Neg for Vec2 {
    type Output = Vec2;
    fn neg(self) -> Vec2 {
        Vec2::new(-self.x, -self.z)
    }
}

// ---------------------------------------------------------------------------------------------------------------------
// Entities
// ---------------------------------------------------------------------------------------------------------------------

/// NPC handle (01 §5.3). Slots are never reused (spawn order = journal order, REC:223-250), so `gen` stays 0 today;
/// it is kept for the contract.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct NpcId {
    pub index: u32,
    pub gen: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum EntityRef {
    Player(Slot),
    Npc(NpcId),
}

// ---------------------------------------------------------------------------------------------------------------------
// Script-neutral values (01 §4.2)
// ---------------------------------------------------------------------------------------------------------------------

/// Script-neutral value tree (no Rhai types in sim-core). Maps are ordered (BTreeMap) like Rhai's Map.
#[derive(Clone, Debug, PartialEq, Default, Serialize, Deserialize)]
pub enum Value {
    #[default]
    Unit,
    Bool(bool),
    Int(i64),
    Float(f64),
    Str(String),
    Vec2(Vec2),
    Array(Vec<Value>),
    Map(BTreeMap<String, Value>),
}

impl Value {
    pub fn empty_map() -> Value {
        Value::Map(BTreeMap::new())
    }
    pub fn as_bool(&self) -> Option<bool> {
        match self {
            Value::Bool(b) => Some(*b),
            _ => None,
        }
    }
    pub fn as_int(&self) -> Option<i64> {
        match self {
            Value::Int(i) => Some(*i),
            _ => None,
        }
    }
    /// Float, or an Int converted.
    pub fn as_f64(&self) -> Option<f64> {
        match self {
            Value::Float(f) => Some(*f),
            Value::Int(i) => Some(*i as f64),
            _ => None,
        }
    }
    pub fn as_str(&self) -> Option<&str> {
        match self {
            Value::Str(s) => Some(s),
            _ => None,
        }
    }
    pub fn as_vec2(&self) -> Option<Vec2> {
        match self {
            Value::Vec2(v) => Some(*v),
            _ => None,
        }
    }
    pub fn as_map(&self) -> Option<&BTreeMap<String, Value>> {
        match self {
            Value::Map(m) => Some(m),
            _ => None,
        }
    }
    pub fn as_map_mut(&mut self) -> Option<&mut BTreeMap<String, Value>> {
        match self {
            Value::Map(m) => Some(m),
            _ => None,
        }
    }
}

// ---------------------------------------------------------------------------------------------------------------------
// Text (06 §2): keys and arguments, never displayed text
// ---------------------------------------------------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Text {
    pub key: String,
    /// Sorted by name (Rhai map order, 06 §2).
    pub args: Vec<(String, TextArg)>,
}

impl Text {
    /// A message without arguments.
    pub fn key(key: impl Into<String>) -> Text {
        Text { key: key.into(), args: Vec::new() }
    }

    /// A message with arguments; they are sorted by name so two equal texts compare equal.
    pub fn with(key: impl Into<String>, args: Vec<(&str, TextArg)>) -> Text {
        let mut args: Vec<(String, TextArg)> = args.into_iter().map(|(k, v)| (k.to_string(), v)).collect();
        args.sort_by(|a, b| a.0.cmp(&b.0));
        Text { key: key.into(), args }
    }

    pub fn arg(&self, name: &str) -> Option<&TextArg> {
        self.args.iter().find(|(k, _)| k == name).map(|(_, v)| v)
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum TextArg {
    /// "%d"
    Int(i64),
    /// "%.1f" -> decimals = 1 ; formatted by xivsim, not by Fluent (06 §4)
    Num { value: f64, decimals: u8 },
    /// Untranslated identifier shown as is (e.g. vuln key, SEQ:867)
    Raw(String),
    /// Localized role name ("role-t1")
    Role(Slot),
    /// Localized game name by id
    Game(GameRef),
    /// Nested message (e.g. DEATH: <reason>, SEQ:882)
    Text(Box<Text>),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct GameRef {
    pub sheet: GameSheet,
    pub id: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum GameSheet {
    Action,
    Status,
    BNpcName,
    PlaceName,
    ContentFinderCondition,
    ClassJob,
    TerritoryType,
}

/// Text keys emitted by the engine itself (generic messages of `packs/common/locales/*.ftl`, 06 §3.1).
pub mod keys {
    /// SEQ:882 "DEATH: " + reason
    pub const FAIL_DEATH: &str = "fail-death";
    /// SEQ:867 "%s (hit by %s with %s)"
    pub const FAIL_HIT_WITH_VULN: &str = "fail-hit-with-vuln";
    /// SEQ:893 "%s hit by %d %s"
    pub const FAIL_HIT_BY_N: &str = "fail-hit-by-n";
    /// tea_arena.gd:176 "%s hit deathwall."
    pub const FAIL_DEATHWALL: &str = "fail-deathwall";
    /// bot.gd:14 "<role> (Bot)"
    pub const NODE_NAME_BOT: &str = "node-name-bot";
    /// player.tscn:12 "Player"
    pub const NODE_NAME_HUMAN: &str = "node-name-human";
    /// SEQ:158 "Mechanic clean."
    pub const END_CLEAN: &str = "end-clean";
    /// SEQ:158 "Mechanic over: %d error(s)."
    pub const END_OVER: &str = "end-over";
    /// FailRule::foreign_kills (01 §11.1): no Godot sentence exists, new key (09-implementation-notes, sim-core).
    pub const FAIL_HIT_FOREIGN: &str = "fail-hit-foreign";
    /// FailRule::min_stack (01 §11.1): no Godot sentence exists, new key (09-implementation-notes, sim-core).
    pub const FAIL_STACK_TOO_SMALL: &str = "fail-stack-too-small";
    /// NPC name given by a game id only (no pack key): `{ $name }` with a Game(BNpcName) argument.
    pub const GAME_NAME: &str = "game-name";
    /// Fallback name of the built-in helper when the pack does not declare `[npc.helper]` (SEQ:390 "Helper").
    pub const NPC_HELPER: &str = "npc-helper";
}
