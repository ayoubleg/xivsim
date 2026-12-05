//! Journal writer: the oracle format, schema 1, as produced by REC (`tea_oracle_recorder.gd`, oracle/README.md):
//! header, `event`, `tick`, `verdict` lines, so a run can be diffed line by line against the Godot oracle.
//!
//! Rules copied from REC: floats `snappedf(v, 0.0001)` and `-0.0` written `0.0` (REC:295-299); keys always in the same
//! order (REC builds dictionaries in a fixed order; `JSON.stringify(d, "", false)` keeps insertion order); players
//! `face` = null without model; player statuses `{sid, name, stacks, rem, tick_left}` (REC:255-270), NPC statuses
//! `{sid, dur, since, param}` (REC:246-249); entities: seats then live NPCs in spawn order (REC:223-250). Like REC,
//! the lines are kept in memory and written at the verdict, header first (choices are only known once drawn).

use std::collections::BTreeMap;
use std::io::Write;

use crate::event::{SimEvent, StampedEvent};
use crate::types::{EntityRef, NpcId, Slot, Text, TextArg, Vec2};
use crate::world::{DrawKind, DrawSource, RunState, World};
use crate::TICK_HZ;

/// `rng_draw.kind` names (oracle/README.md).
pub fn draw_kind_name(k: DrawKind) -> &'static str {
    match k {
        DrawKind::Choice => "choice",
        DrawKind::Roll => "roll",
        DrawKind::RollShuffle => "roll_shuffle",
        DrawKind::ChoiceOr => "choice_or",
    }
}

/// `rng_draw.source` names (oracle/README.md).
pub fn draw_source_name(s: DrawSource) -> &'static str {
    match s {
        DrawSource::Rng => "rng",
        DrawSource::Forced => "forced",
        DrawSource::Default => "default",
    }
}

/// Renders a text key in a language (implemented by `pack::i18n::Localizer`, 06 §7).
pub trait TextRenderer {
    fn render(&self, lang: &str, text: &Text) -> String;

    /// Label of option `index` (identifier `option`) of the choice `choice` (rng_draw `options`). By default the
    /// identifier is a text key; a renderer that knows the generated options of a pack (03 §3.4) labels them.
    fn choice_option(&self, lang: &str, choice: &str, index: usize, option: &str) -> String {
        let _ = (choice, index);
        self.render(lang, &Text::key(option.to_string()))
    }
}

/// Renderer without translations: `key` or `key(arg=value, ...)`. For tests and tools without a pack.
#[derive(Clone, Copy, Debug, Default)]
pub struct KeyRenderer;

impl TextRenderer for KeyRenderer {
    #[allow(clippy::only_used_in_recursion)]
    fn render(&self, lang: &str, text: &Text) -> String {
        if text.args.is_empty() {
            return text.key.clone();
        }
        let args: Vec<String> = text
            .args
            .iter()
            .map(|(k, v)| {
                let s = match v {
                    TextArg::Int(i) => i.to_string(),
                    TextArg::Num { value, decimals } => godot_fixed(*value, *decimals),
                    TextArg::Raw(s) => s.clone(),
                    TextArg::Role(s) => format!("role-{}", s.key()),
                    TextArg::Game(g) => format!("{:?}#{}", g.sheet, g.id),
                    TextArg::Text(t) => self.render(lang, t),
                };
                format!("{k}={s}")
            })
            .collect();
        format!("{}({})", text.key, args.join(", "))
    }
}

/// GDScript `"%.Nf" % value`: a tie is rounded AWAY from zero, not to even as Rust's `{:.N}` does (measured on ORA
/// p2/m4: P2:1414 formats SHIELD_TOL_DEG = 22.5 with "%.0f" as "23"). 09-implementation-notes "tea-p2".
pub fn godot_fixed(value: f64, decimals: u8) -> String {
    let d = decimals.min(16) as i32;
    let scale = 10f64.powi(d);
    let scaled = value * scale;
    let rounded = if scaled.is_finite() && scaled.abs() < 1e15 { scaled.round() / scale } else { value };
    format!("{:.*}", d as usize, rounded)
}

// ---------------------------------------------------------------------------------------------------------------------
// Numbers and a small ordered JSON writer
// ---------------------------------------------------------------------------------------------------------------------

/// Godot `snappedf(v, 0.0001)` = `floor(v / 0.0001 + 0.5) * 0.0001`, then `-0.0` -> `0.0` (REC:295-299). The value is
/// rebuilt as `n / 10000` so its shortest decimal form is the 4-decimal one Godot prints.
pub fn snap(v: f64) -> f64 {
    let n = (v / 0.0001 + 0.5).floor();
    let r = n / 10000.0;
    if r == 0.0 {
        0.0
    } else {
        r
    }
}

/// A snapped float as Godot's JSON writes it: always with a fractional part ("100.0", "63.0167").
pub fn fmt_float(v: f64) -> String {
    let r = snap(v);
    if !r.is_finite() {
        return "null".to_string();
    }
    let s = format!("{r:?}");
    if s.contains('.') || s.contains('e') || s.contains("inf") || s.contains("NaN") {
        s
    } else {
        format!("{s}.0")
    }
}

/// JSON string literal.
pub fn fmt_str(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{8}' => out.push_str("\\b"),
            '\u{c}' => out.push_str("\\f"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// Ordered JSON object writer (keys in insertion order, like a Godot Dictionary).
#[derive(Default)]
pub struct Obj {
    buf: String,
}

impl Obj {
    pub fn new() -> Obj {
        Obj { buf: String::from("{") }
    }
    fn key(&mut self, k: &str) {
        if self.buf.len() > 1 {
            self.buf.push(',');
        }
        self.buf.push_str(&fmt_str(k));
        self.buf.push(':');
    }
    /// Raw JSON value.
    pub fn raw(mut self, k: &str, v: &str) -> Obj {
        self.key(k);
        self.buf.push_str(v);
        self
    }
    pub fn str(self, k: &str, v: &str) -> Obj {
        let v = fmt_str(v);
        self.raw(k, &v)
    }
    pub fn int(self, k: &str, v: i64) -> Obj {
        self.raw(k, &v.to_string())
    }
    pub fn float(self, k: &str, v: f64) -> Obj {
        let v = fmt_float(v);
        self.raw(k, &v)
    }
    pub fn opt_float(self, k: &str, v: Option<f64>) -> Obj {
        match v {
            Some(v) => self.float(k, v),
            None => self.raw(k, "null"),
        }
    }
    pub fn bool(self, k: &str, v: bool) -> Obj {
        self.raw(k, if v { "true" } else { "false" })
    }
    pub fn null(self, k: &str) -> Obj {
        self.raw(k, "null")
    }
    pub fn end(mut self) -> String {
        self.buf.push('}');
        self.buf
    }
}

fn arr(items: impl IntoIterator<Item = String>) -> String {
    let v: Vec<String> = items.into_iter().collect();
    format!("[{}]", v.join(","))
}

// ---------------------------------------------------------------------------------------------------------------------
// Header
// ---------------------------------------------------------------------------------------------------------------------

/// Header line (oracle README §1). Every field is filled by the caller (cli knows the pack, the labels and its own
/// version); `rolled` can be filled from the world at the verdict ([`Header::auto_rolled`]).
#[derive(Clone, Debug, PartialEq)]
pub struct Header {
    /// 1 or 2 (oracle/README.md: schema 2 adds `draws`, `rng`, `config` and the `rng_draw` / `config_read` events)
    pub schema: u32,
    pub game_phase: Option<u8>,
    /// "mechanic" | "phase" | "full_pull"
    pub mode: String,
    pub mechanic: Option<HeaderMechanic>,
    pub start: Option<HeaderStart>,
    pub seed: Option<i64>,
    pub choices: Vec<HeaderChoice>,
    /// `"P<phase>.<key>": index`, draw order (REC:320-323)
    pub rolled: Vec<(String, i64)>,
    /// fill `rolled` (and, schema 2, `draws`) from `world.choices` when the verdict is written
    pub auto_rolled: bool,
    /// schema 2: `draws` summary, raw JSON array; filled from the world when `auto_rolled`
    pub draws: Option<String>,
    /// schema 2: `rng` object, raw JSON; a default is written when None
    pub rng: Option<String>,
    /// schema 2: `config` object, raw JSON; filled from the run configuration when None
    pub config: Option<String>,
    pub strat: String,
    pub git_commit: String,
    pub clock: HeaderClock,
    pub coords: String,
    pub player_role: String,
    pub spectate: bool,
    pub human_controlled: Vec<String>,
    pub graphics: Option<HeaderGraphics>,
    pub args: Vec<String>,
    pub godot: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct HeaderMechanic {
    /// 1-based
    pub index: u32,
    pub name: String,
    /// -1 = end of phase
    pub end: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct HeaderStart {
    pub index: u32,
    pub name: String,
    pub t: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct HeaderChoice {
    pub key: String,
    pub label: String,
    pub value: i64,
    pub option: Option<String>,
    pub forced: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct HeaderClock {
    pub frame_dt_min: f64,
    pub frame_dt_max: f64,
    pub fixed: bool,
    pub fps: u32,
    pub physics_ticks_per_second: u32,
    pub sample: String,
}

impl Default for HeaderClock {
    /// A fixed 60 Hz clock, the oracle's sample description (REC:358-361).
    fn default() -> HeaderClock {
        HeaderClock {
            frame_dt_min: 1.0 / TICK_HZ as f64,
            frame_dt_max: 1.0 / TICK_HZ as f64,
            fixed: true,
            fps: TICK_HZ,
            physics_ticks_per_second: TICK_HZ,
            sample: "one tick line per frame, after every node processed; with --fixed-fps 60 a frame = 1/60 s = one physics tick".into(),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct HeaderGraphics {
    pub game_anims: bool,
    pub tea_snapshots: bool,
}

/// REC:362
pub const COORDS: &str = "game yalms: x east, z south, centre (100,100); y = height in yalms; face = compass deg (0 N, 90 E)";

impl Header {
    /// Header with the fixed parts of the oracle format; the caller fills the rest.
    pub fn new(mode: &str, strat: &str, seed: u64) -> Header {
        Header {
            schema: 2,
            game_phase: None,
            mode: mode.to_string(),
            mechanic: None,
            start: None,
            seed: Some(seed as i64),
            choices: Vec::new(),
            rolled: Vec::new(),
            auto_rolled: true,
            draws: None,
            rng: None,
            config: None,
            strat: strat.to_string(),
            git_commit: String::new(),
            clock: HeaderClock::default(),
            coords: COORDS.to_string(),
            player_role: Slot::T1.key().to_string(),
            spectate: true,
            human_controlled: Vec::new(),
            graphics: None,
            args: Vec::new(),
            godot: String::new(),
        }
    }

    /// `rolled` from the world: visible keys (not "_"), in draw order, `P<phase+1>.<key>`.
    pub fn rolled_from(world: &World) -> Vec<(String, i64)> {
        world
            .choices
            .in_draw_order()
            .into_iter()
            .filter(|(k, _)| !k.starts_with('_'))
            .map(|(k, r)| (format!("P{}.{}", r.phase as u32 + 1, k), r.value as i64))
            .collect()
    }

    /// Schema 2 `draws`: `{i, t, kind, key, n, result, source}` per draw, in draw order (oracle/README.md). A fixed
    /// default of a declaration is written like Godot's `choice_or` default: `kind` "config_read", `n` null,
    /// `source` "default".
    pub fn draws_from(world: &World) -> String {
        arr(world.choices.in_draw_order().into_iter().map(|(k, r)| {
            let key = k.strip_prefix('_').unwrap_or(k);
            let o = Obj::new().int("i", r.order as i64).float("t", r.at_tick as f64 / TICK_HZ as f64);
            let o = if r.source == DrawSource::Default {
                o.str("kind", "config_read").str("key", key).null("n")
            } else {
                o.str("kind", draw_kind_name(r.kind)).str("key", key).int("n", r.count as i64)
            };
            o.int("result", r.value as i64).str("source", draw_source_name(r.source)).end()
        }))
    }

    /// Schema 2 `rng` written by xivsim: every draw is journaled by construction (one stream per key, 01 §13.2).
    pub fn rng_from(world: &World) -> String {
        let n = world.choices.resolved.len() as i64;
        let k = world.choices.resolved.values().filter(|r| r.source == DrawSource::Rng).count() as i64;
        Obj::new()
            .bool("probe", true)
            .int("journaled", n)
            .int("global_rng_draws", k)
            .raw("unobserved_global_rng_consumers", "[]")
            .end()
    }

    /// Schema 2 `config` from the run configuration: `pt_list_order` (= `RunConfig::party_order`) and `player_role`
    /// (= index of `RunConfig::focus`).
    pub fn config_from(world: &World) -> String {
        let o = Obj::new()
            .raw("pt_list_order", &arr(world.config.party_order.iter().map(|s| fmt_str(s.key()))))
            .int("player_role", world.config.focus.index() as i64);
        // R10 / R12: the practice settings, each written only when on
        let o = if world.config.immortal_players { o.bool("immortal_players", true) } else { o };
        let o = if world.config.immortal_bots { o.bool("immortal_bots", true) } else { o };
        o.end()
    }

    pub fn to_json(&self) -> String {
        let mut o = Obj::new().str("type", "header").int("schema", self.schema as i64);
        o = match self.game_phase {
            Some(p) => o.int("game_phase", p as i64),
            None => o.null("game_phase"),
        };
        o = o.str("mode", &self.mode);
        o = match &self.mechanic {
            Some(m) => {
                let v = Obj::new().int("index", m.index as i64).str("name", &m.name).float("end", m.end).end();
                o.raw("mechanic", &v)
            }
            None => o.null("mechanic"),
        };
        o = match &self.start {
            Some(s) => {
                let v = Obj::new().int("index", s.index as i64).str("name", &s.name).float("t", s.t).end();
                o.raw("start", &v)
            }
            None => o.null("start"),
        };
        o = match self.seed {
            Some(s) => o.int("seed", s),
            None => o.null("seed"),
        };
        let choices = arr(self.choices.iter().map(|c| {
            let mut x = Obj::new().str("key", &c.key).str("label", &c.label).int("value", c.value);
            x = match &c.option {
                Some(op) => x.str("option", op),
                None => x.null("option"),
            };
            x.bool("forced", c.forced).end()
        }));
        o = o.raw("choices", &choices);
        let mut rolled = Obj::new();
        for (k, v) in &self.rolled {
            rolled = rolled.int(k, *v);
        }
        o = o.raw("rolled", &rolled.end());
        if self.schema >= 2 {
            o = o.raw("draws", self.draws.as_deref().unwrap_or("[]"));
            o = o.raw("rng", self.rng.as_deref().unwrap_or("{}"));
            o = o.raw("config", self.config.as_deref().unwrap_or("{}"));
        }
        o = o.str("strat", &self.strat).str("git_commit", &self.git_commit);
        let c = &self.clock;
        let clock = Obj::new()
            .float("frame_dt_min", c.frame_dt_min)
            .float("frame_dt_max", c.frame_dt_max)
            .bool("fixed", c.fixed)
            .int("fps", c.fps as i64)
            .int("physics_ticks_per_second", c.physics_ticks_per_second as i64)
            .str("sample", &c.sample)
            .end();
        o = o.raw("clock", &clock).str("coords", &self.coords).str("player_role", &self.player_role);
        o = o.bool("spectate", self.spectate);
        o = o.raw("human_controlled", &arr(self.human_controlled.iter().map(|s| fmt_str(s))));
        o = match &self.graphics {
            Some(g) => {
                let v = Obj::new().bool("game_anims", g.game_anims).bool("tea_snapshots", g.tea_snapshots).end();
                o.raw("graphics", &v)
            }
            None => o.null("graphics"),
        };
        o = o.raw("args", &arr(self.args.iter().map(|s| fmt_str(s))));
        o.str("godot", &self.godot).end()
    }
}

// ---------------------------------------------------------------------------------------------------------------------
// Writer
// ---------------------------------------------------------------------------------------------------------------------

/// See [`JournalWriter::mark`].
#[derive(Clone, Debug, PartialEq)]
pub struct JournalMark {
    lines: usize,
    ids: BTreeMap<NpcId, String>,
    oid_count: BTreeMap<u32, u32>,
}

pub struct JournalWriter<W: Write> {
    out: W,
    header: Header,
    lines: Vec<String>,
    /// NPC id -> journal id, learnt from `NpcSpawned` events like REC (REC:100-104)
    ids: BTreeMap<NpcId, String>,
    oid_count: BTreeMap<u32, u32>,
    /// also write the extension events (status_expired, script_error, silent_fail); off = oracle schema only
    pub include_extensions: bool,
    /// language of `text`, `name` and `text_en` (06 §4)
    pub lang: String,
    /// language of `text_fr`
    pub lang_fr: String,
    written: bool,
}

impl<W: Write> JournalWriter<W> {
    pub fn new(out: W, header: Header) -> Self {
        JournalWriter {
            out,
            header,
            lines: Vec::new(),
            ids: BTreeMap::new(),
            oid_count: BTreeMap::new(),
            include_extensions: false,
            lang: "en".into(),
            lang_fr: "fr".into(),
            written: false,
        }
    }

    pub fn header_mut(&mut self) -> &mut Header {
        &mut self.header
    }

    /// Lines buffered so far (without the header).
    pub fn lines(&self) -> &[String] {
        &self.lines
    }

    /// Writer state at this point of the run, for hosts that restore world snapshots (04 §6). Added by the session
    /// crate: the lines are append-only, so a mark is the line count plus the small id tables.
    pub fn mark(&self) -> JournalMark {
        JournalMark { lines: self.lines.len(), ids: self.ids.clone(), oid_count: self.oid_count.clone() }
    }

    /// Goes back to a mark taken earlier in the same run: later lines are dropped. No effect once written.
    pub fn rewind_to(&mut self, mark: &JournalMark) {
        if self.written {
            return;
        }
        self.lines.truncate(mark.lines);
        self.ids = mark.ids.clone();
        self.oid_count = mark.oid_count.clone();
    }

    fn id(&self, e: EntityRef, world: &World) -> String {
        match e {
            EntityRef::Player(s) => s.key().to_string(),
            EntityRef::Npc(id) => self
                .ids
                .get(&id)
                .cloned()
                .or_else(|| world.npcs.get(id.index as usize).map(|s| s.journal_id.clone()))
                .unwrap_or_else(|| format!("?{}", id.index)),
        }
    }

    fn id_json(&self, e: Option<EntityRef>, world: &World) -> String {
        match e {
            Some(e) => fmt_str(&self.id(e, world)),
            None => "null".into(),
        }
    }

    pub fn events(&mut self, events: &[StampedEvent], world: &World, text: &dyn TextRenderer) -> std::io::Result<()> {
        for se in events {
            if let Some(line) = self.event_line(se, world, text) {
                self.lines.push(line);
            }
        }
        Ok(())
    }

    fn event_line(&mut self, se: &StampedEvent, world: &World, text: &dyn TextRenderer) -> Option<String> {
        if !se.ev.in_oracle_schema() && !self.include_extensions {
            return None;
        }
        let name = se.ev.journal_name()?;
        if let SimEvent::NpcSpawned { id, oid, .. } = &se.ev {
            let n = self.oid_count.entry(*oid).or_insert(0);
            let computed = format!("{:X}#{}", oid, *n);
            *n += 1;
            let jid = world.npcs.get(id.index as usize).map(|s| s.journal_id.clone()).unwrap_or(computed);
            self.ids.insert(*id, jid);
        }
        let o = Obj::new()
            .str("type", "event")
            .int("f", se.frame as i64)
            .float("t", se.t())
            .float("pt", se.pt())
            .str("ev", name);
        let lang = self.lang.clone();
        let o = match &se.ev {
            SimEvent::PhaseStarted { phase } => o.int("phase", *phase as i64),
            SimEvent::NpcSpawned { id, oid, name_id, name, hitbox, visible, targetable, pos, y, face } => o
                .str("id", &self.id(EntityRef::Npc(*id), world))
                .int("oid", *oid as i64)
                .str("name", &text.render(&lang, name))
                .int("name_id", *name_id as i64)
                .float("hitbox", *hitbox)
                .bool("visible", *visible)
                .bool("targetable", *targetable)
                .float("x", pos.x)
                .float("z", pos.z)
                .float("y", *y)
                .float("face", *face),
            SimEvent::NpcRemoved { id } => o.str("id", &self.id(EntityRef::Npc(*id), world)),
            SimEvent::CastStarted { src, aid, cast_s, tgt } => o
                .raw("src", &self.id_json(Some(*src), world))
                .int("aid", *aid as i64)
                .float("cast", *cast_s)
                .raw("tgt", &self.id_json(*tgt, world)),
            SimEvent::ActionEffect { src, aid, targets, pos } => {
                let p = pos.unwrap_or(crate::geom::CENTER);
                o.raw("src", &self.id_json(Some(*src), world))
                    .int("aid", *aid as i64)
                    .raw("targets", &arr(targets.iter().map(|t| self.id_json(Some(*t), world))))
                    .raw("pos", &arr([fmt_float(p.x), fmt_float(p.z)]))
            }
            SimEvent::StatusParam { tgt, sid, param } => o
                .raw("tgt", &self.id_json(Some(*tgt), world))
                .int("sid", *sid as i64)
                .int("param", *param as i64),
            SimEvent::StatusAdded { tgt, sid, dur, src } => o
                .raw("tgt", &self.id_json(Some(*tgt), world))
                .int("sid", *sid as i64)
                .float("dur", *dur)
                .raw("src", &self.id_json(*src, world)),
            SimEvent::StatusRemoved { tgt, sid } | SimEvent::StatusExpired { tgt, sid } => {
                o.raw("tgt", &self.id_json(Some(*tgt), world)).int("sid", *sid as i64)
            }
            SimEvent::TetherCreated { src, tgt, tether } => o
                .raw("src", &self.id_json(Some(*src), world))
                .raw("tgt", &self.id_json(Some(*tgt), world))
                .int("tether", *tether as i64),
            SimEvent::TetherRemoved { src, tgt } => {
                o.raw("src", &self.id_json(Some(*src), world)).raw("tgt", &self.id_json(*tgt, world))
            }
            SimEvent::Headmarker { tgt, icon } => {
                o.raw("tgt", &self.id_json(Some(*tgt), world)).int("icon", *icon as i64)
            }
            SimEvent::VfxSpawned { tgt, path } => o.raw("tgt", &self.id_json(Some(*tgt), world)).str("path", path),
            SimEvent::DirectorUpdate { category } => o.int("category", *category as i64),
            SimEvent::NpcYell { src, text: t, ago } => o
                .raw("src", &self.id_json(Some(*src), world))
                .str("text_en", &text.render(&lang, t))
                .str("text_fr", &text.render(&self.lang_fr, t))
                .float("ago", *ago),
            SimEvent::Fail { text: t } | SimEvent::EndSummary { text: t } | SimEvent::SilentFail { text: t } => {
                o.str("text", &text.render(&lang, t))
            }
            SimEvent::AggroChanged { id, holder } => o
                .str("id", &self.id(EntityRef::Npc(*id), world))
                .raw("holder", &holder.map(|s| fmt_str(s.key())).unwrap_or_else(|| "null".into())),
            SimEvent::HpCheckpoint { id, pct } => o.str("id", &self.id(EntityRef::Npc(*id), world)).float("pct", *pct),
            SimEvent::NpcState { id, visible, targetable } => o
                .str("id", &self.id(EntityRef::Npc(*id), world))
                .bool("visible", *visible)
                .bool("targetable", *targetable),
            SimEvent::NpcTeleported { id, pos } => o
                .str("id", &self.id(EntityRef::Npc(*id), world))
                .float("x", pos.x)
                .float("z", pos.z),
            SimEvent::SeqFinished { game_phase, fail_count } => {
                o.int("game_phase", *game_phase as i64).int("fail_count", *fail_count as i64)
            }
            SimEvent::RngDraw { i, kind, key, n, options, result, source, phase, shuffle } => {
                if self.header.schema < 2 {
                    return None;
                }
                if *source == DrawSource::Default {
                    // Godot `choice_or` with no stored choice: a config read that returns the fixed default, no draw
                    // (oracle/README.md `config_read`; `default` -2 is the get_choice sentinel of SEQ:659).
                    let o = Obj::new()
                        .str("type", "event")
                        .int("f", se.frame as i64)
                        .float("t", se.t())
                        .float("pt", se.pt())
                        .str("ev", "config_read")
                        .int("i", *i as i64)
                        .str("kind", "config_read")
                        .str("key", key)
                        .int("default", -2)
                        .null("stored")
                        .bool("forced", false)
                        .bool("logic", true)
                        .str("outcome", "default")
                        .int("result", *result as i64);
                    return Some(o.end());
                }
                let opts = if options.is_empty() {
                    "null".to_string()
                } else {
                    arr(options.iter().enumerate().map(|(n, k)| fmt_str(&text.choice_option(&lang, key, n, k))))
                };
                // A forced `choice_or` (SEQ:659-662): Godot first reads the config (`config_read`, forced, outcome
                // pick), then draws through choice() (measured: ORA p1/m1 forced journals, lines i=3 then i=4). The
                // read is written as its own line just before the draw; both carry the draw's `i` (the comparator
                // ignores `i`, and xivsim counts one resolution per key).
                let read = if *kind == DrawKind::ChoiceOr && *source == DrawSource::Forced {
                    Some(
                        Obj::new()
                            .str("type", "event")
                            .int("f", se.frame as i64)
                            .float("t", se.t())
                            .float("pt", se.pt())
                            .str("ev", "config_read")
                            .int("i", *i as i64)
                            .str("kind", "config_read")
                            .str("key", key)
                            .int("default", -2)
                            .null("stored")
                            .bool("forced", true)
                            .bool("logic", true)
                            .str("outcome", "pick")
                            .end(),
                    )
                } else {
                    None
                };
                let mut o = o
                    .int("i", *i as i64)
                    .str("kind", draw_kind_name(*kind))
                    .str("key", key)
                    .int("n", *n as i64)
                    .raw("options", &opts)
                    .int("result", *result as i64)
                    .str("source", draw_source_name(*source))
                    .int("phase", *phase as i64 + 1);
                if let Some((k, round)) = shuffle {
                    o = o.raw("shuffle", &Obj::new().str("key", k).int("i", *round as i64).end());
                }
                if let Some(read) = read {
                    // two journal lines for one event (the buffer is written line by line with '\n')
                    return Some(format!("{read}\n{}", o.end()));
                }
                o
            }
            SimEvent::ScriptError { error } => o
                .str("file", &error.file)
                .int("line", error.line as i64)
                .int("col", error.col as i64)
                .raw("function", &error.function.as_deref().map(fmt_str).unwrap_or_else(|| "null".into()))
                .str("message", &error.message),
            _ => return None,
        };
        Some(o.end())
    }

    /// `tick` line of the sample just produced by `Sim::step` (after step 7; REC:220-252).
    pub fn tick(&mut self, world: &World, _text: &dyn TextRenderer) -> std::io::Result<()> {
        let rt = world.clock.run_tick;
        let mut ents = Vec::with_capacity(8 + world.npcs.len());
        for p in &world.players {
            let st = arr(p.statuses.iter().map(|s| {
                Obj::new()
                    .int("sid", s.sid as i64)
                    .str("name", &s.name)
                    .int("stacks", s.stacks as i64)
                    .float("rem", s.rem(rt))
                    .float("tick_left", s.tick_left(rt))
                    .end()
            }));
            ents.push(
                Obj::new()
                    .str("id", p.slot.key())
                    .float("x", p.pos.x)
                    .float("z", p.pos.z)
                    .float("y", p.y)
                    .opt_float("face", p.face)
                    .bool("alive", !p.dead)
                    .float("speed", p.speed(rt))
                    .raw("st", &st)
                    .end(),
            );
        }
        for (id, n) in world.live_npcs() {
            let st = arr(n.statuses.iter().map(|s| {
                let o = Obj::new()
                    .int("sid", s.sid as i64)
                    .float("dur", s.duration)
                    .float("since", s.applied_tick as f64 / TICK_HZ as f64);
                match s.param {
                    Some(p) => o.int("param", p as i64),
                    None => o.null("param"),
                }
                .end()
            }));
            let mut o = Obj::new()
                .str("id", &self.id(EntityRef::Npc(id), world))
                .float("x", n.pos.x)
                .float("z", n.pos.z)
                .float("y", n.y)
                .float("face", n.face)
                .bool("alive", true)
                .bool("visible", n.visible)
                .bool("targetable", n.targetable);
            // R23: the persistent tint (True Heart gold), only written when the NPC has one
            if let Some(t) = &n.tint {
                o = o.str("tint", t);
            }
            ents.push(o.raw("st", &st).end());
        }
        let line = Obj::new()
            .str("type", "tick")
            .int("f", world.frame.saturating_sub(1) as i64)
            .float("t", world.now())
            .float("pt", world.pull_time())
            .int("phase", world.clock.phase as i64 + 1)
            .raw("ents", &arr(ents))
            .end();
        self.lines.push(line);
        Ok(())
    }

    /// Verdict line (REC:183-201), then the whole file: header, buffered lines, verdict.
    pub fn verdict(&mut self, world: &World) -> std::io::Result<()> {
        let (ended, reason) = match world.run_state {
            RunState::Ended { .. } => (true, "end"),
            RunState::ScriptError => (false, "script_error"),
            RunState::Running => (false, "timeout"),
        };
        let dead = arr(Slot::ALL.into_iter().filter(|s| world.player(*s).dead).map(|s| fmt_str(s.key())));
        let dt = 1.0 / TICK_HZ as f64;
        let line = Obj::new()
            .str("type", "verdict")
            .int("f", world.frame as i64)
            .float("t", world.now())
            .float("pt", world.pull_time())
            .bool("ended", ended)
            .str("reason", reason)
            .bool("clean", ended && world.fail_count == 0)
            .int("fail_count", world.fail_count as i64)
            .int("fails_listed", world.fails_listed() as i64)
            .raw("dead", &dead)
            .float("dt_min", dt)
            .float("dt_max", dt);
        // R10: a run with prevented deaths is never clean; the line says how many (absent when there are none, so a
        // run without the setting writes the same bytes as before)
        let line = (if world.prevented_deaths() > 0 {
            line.str("outcome", "completed_with_prevented_deaths")
                .int("prevented_deaths", world.prevented_deaths() as i64)
                .int("prevented_deaths_players", world.prevented_deaths_players as i64)
                .int("prevented_deaths_bots", world.prevented_deaths_bots as i64)
        } else {
            line
        })
        .end();
        self.lines.push(line);
        if self.header.auto_rolled {
            self.header.rolled = Header::rolled_from(world);
            self.header.draws = Some(Header::draws_from(world));
        }
        if self.header.rng.is_none() {
            self.header.rng = Some(Header::rng_from(world));
        }
        if self.header.config.is_none() {
            self.header.config = Some(Header::config_from(world));
        }
        self.flush_all()
    }

    fn flush_all(&mut self) -> std::io::Result<()> {
        if self.written {
            return Ok(());
        }
        self.written = true;
        writeln!(self.out, "{}", self.header.to_json())?;
        for l in &self.lines {
            writeln!(self.out, "{l}")?;
        }
        self.out.flush()
    }

    pub fn into_inner(self) -> W {
        self.out
    }
}

/// Position helper for tests and tools: `[x, z]` as the journal writes it.
pub fn fmt_pos(p: Vec2) -> String {
    arr([fmt_float(p.x), fmt_float(p.z)])
}
