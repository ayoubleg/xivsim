//! `xivsim-cli replay looks <replay> --out <folder>`: the looks of the eight party members of a recording of the game (docs/tech/chara-import.md,
//! section "Replay"), one file of the sim's appearance format and one Glamourer design per seat, and a report without any character name.

use std::fmt::Write as _;
use std::path::PathBuf;

use xivsim_extract::sqpack::SqPack;
use xivsim_xivformats::appearance::Appearance;
use xivsim_xivformats::chara::CharaSlot;
use xivsim_xivformats::excel::Language;
use xivsim_xivformats::items::ItemSheet;
use xivsim_xivformats::look_design::{design_text, resolve_items, ItemIndex, Resolution};
use xivsim_xivformats::replay_looks::{assign_roles, job_info, read_players, ReadOptions};
use xivsim_xivformats::source::GameSource;
use xivsim_xivformats::stain::StainSheet;

/// The game's archives as a source of game files.
struct Sq(SqPack);

impl GameSource for Sq {
    fn read(&self, game_path: &str) -> xivsim_xivformats::Result<Vec<u8>> {
        self.0.read(game_path).map_err(|e| match e {
            xivsim_extract::sqpack::ReadError::NotFound => xivsim_xivformats::FormatError::NotFound(game_path.to_string()),
            e => xivsim_xivformats::FormatError::Io { path: game_path.to_string(), message: e.to_string() },
        })
    }
    fn exists(&self, game_path: &str) -> bool {
        self.0.exists(game_path)
    }
}

const RACES: [&str; 8] = ["Hyur", "Elezen", "Lalafel", "Miqo'te", "Roegadyn", "Au Ra", "Hrothgar", "Viera"];
const CLANS: [&str; 16] = [
    "Midlander", "Highlander", "Wildwood", "Duskwight", "Plainsfolk", "Dunesfolk", "Seeker of the Sun", "Keeper of the Moon", "Sea Wolf", "Hellsguard", "Raen", "Xaela", "Helions",
    "The Lost", "Rava", "Veena",
];

fn describe(a: &Appearance) -> String {
    let c = &a.customize;
    let race = RACES.get((c.race as usize).wrapping_sub(1)).copied().unwrap_or("?");
    let clan = CLANS.get((c.tribe as usize).wrapping_sub(1)).copied().unwrap_or("?");
    format!("{race} ({clan}), {}", if c.gender == 0 { "male" } else { "female" })
}

/// Where the model files of a worn piece live (to check that the id names something the game has).
fn model_probe(slot: &str, set: u16, kind: u16) -> String {
    match slot {
        "Ears" | "Neck" | "Wrists" | "RFinger" | "LFinger" => format!("chara/accessory/a{set:04}/a{set:04}.imc"),
        "MainHand" | "OffHand" => format!("chara/weapon/w{set:04}/obj/body/b{kind:04}/b{kind:04}.imc"),
        _ => format!("chara/equipment/e{set:04}/e{set:04}.imc"),
    }
}

pub struct LooksArgs {
    pub replay: PathBuf,
    pub out: PathBuf,
    pub game_dir: Option<PathBuf>,
    /// jobs (abbreviations) that sit first in their pair
    pub first: Vec<String>,
}

fn report_resolution(rep: &mut String, items: Option<&ItemSheet>, game: Option<&Sq>, r: &Resolution, dyes: (u8, u8), kind: u16) {
    let _ = write!(rep, "  {:<9} model {}{} v{} dyes {}/{}", r.slot, r.set, if kind != 0 { format!(" type {kind}") } else { String::new() }, r.variant, dyes.0, dyes.1);
    if let Some(g) = game {
        let _ = write!(rep, "; model file {}", if g.exists(&model_probe(r.slot, r.set, kind)) { "present" } else { "NOT FOUND" });
    }
    match (r.found.chosen(), r.from_main) {
        (None, _) => {
            let _ = writeln!(rep, "; no item row has this model");
        }
        (Some(id), true) => {
            let _ = writeln!(rep, "; no off-hand row: first of the {} main-hand rows that carry this model as second model, item {id}", r.found.candidates.len());
        }
        (Some(id), false) => {
            let name = items.and_then(|i| i.name(id)).unwrap_or_default();
            let _ = writeln!(rep, "; item {id} ({name}){}", if r.found.ambiguous() { format!(" AMBIGUOUS: {} rows share it", r.found.candidates.len()) } else { String::new() });
            if r.found.ambiguous() {
                let list: Vec<String> = r.found.candidates.iter().take(8).map(|c| format!("{c} ({})", items.and_then(|i| i.name(*c)).unwrap_or_default())).collect();
                let _ = writeln!(rep, "            candidates: {}{}", list.join(", "), if r.found.candidates.len() > 8 { ", ..." } else { "" });
            }
        }
    }
}

pub fn run(args: LooksArgs) -> Result<String, String> {
    let bytes = std::fs::read(&args.replay).map_err(|e| format!("cannot read the replay: {}", e.kind()))?;
    let looks = read_players(&bytes, ReadOptions::default()).map_err(|e| e.to_string())?;
    let seats = assign_roles(&looks.players, &args.first)?;

    let game = match args.game_dir.clone().or_else(|| std::env::var_os("XIVSIM_GAME_DIR").map(PathBuf::from)) {
        Some(p) => {
            let g = xivsim_extract::Game::open_plain(Some(&p))?;
            Some(Sq(g.sqpack))
        }
        None => None,
    };
    let items = game.as_ref().map(|g| ItemSheet::load(g, Language::English).map_err(|e| format!("item table: {e}"))).transpose()?;
    let index = items.as_ref().map(ItemIndex::build);
    let stains = game.as_ref().and_then(|g| StainSheet::load(g, Language::English).ok());

    std::fs::create_dir_all(&args.out).map_err(|e| format!("{}: {e}", args.out.display()))?;
    let mut rep = String::new();
    let _ = writeln!(rep, "Looks of the party read from a recording (no character name is kept).");
    let _ = writeln!(rep, "Spawn frame: opcode {} with {} data bytes; {} players.", looks.spawn_frame.map(|f| f.0).unwrap_or(0), looks.spawn_frame.map(|f| f.1).unwrap_or(0), looks.players.len());
    for n in &looks.notes {
        let _ = writeln!(rep, "Note: {n}");
    }
    if game.is_none() {
        let _ = writeln!(rep, "No game folder given (--game-dir or XIVSIM_GAME_DIR): item ids are not looked up and no Glamourer design is written.");
    }
    let mut unfound = 0;
    let mut ambiguous = 0;
    for (role, i) in &seats {
        let p = &looks.players[*i];
        let (job, _) = job_info(p.job);
        let mut a = p.appearance.clone();
        a.name = format!("TEA {} {}", role.id().to_uppercase(), job);
        let _ = writeln!(rep, "\n== {} : {} level {}, {}; spawn at {} ms", role.id().to_uppercase(), job, p.level, describe(&a), p.spawn_ms);
        let res = index.as_ref().map(|ix| resolve_items(&mut a, ix));
        let slots: Vec<(&'static str, u16, u16, (u8, u8))> = a
            .pieces
            .iter()
            .map(|(s, p)| (slot_name(*s), p.set, 0u16, (p.dye, p.dye2)))
            .chain(a.main_hand.iter().map(|w| ("MainHand", w.set, w.kind, (w.dye, w.dye2))))
            .chain(a.off_hand.iter().map(|w| ("OffHand", w.set, w.kind, (w.dye, w.dye2))))
            .collect();
        match &res {
            Some(res) => {
                for r in res {
                    let (dyes, kind) = slots.iter().find(|s| s.0 == r.slot).map(|s| (s.3, s.2)).unwrap_or(((0, 0), 0));
                    report_resolution(&mut rep, items.as_ref(), game.as_ref(), r, dyes, kind);
                    unfound += r.found.candidates.is_empty() as usize;
                    ambiguous += (r.found.ambiguous() && !r.from_main) as usize;
                }
            }
            None => {
                for (s, set, kind, dyes) in &slots {
                    let _ = writeln!(rep, "  {s:<9} model {set} type {kind} dyes {}/{}", dyes.0, dyes.1);
                }
            }
        }
        if let Some(st) = &stains {
            let bad: Vec<u8> = slots.iter().flat_map(|s| [s.3 .0, s.3 .1]).filter(|d| *d != 0 && st.get(*d).is_none()).collect();
            if !bad.is_empty() {
                let _ = writeln!(rep, "  dyes not in the Stain sheet: {bad:?}");
            }
        }
        std::fs::write(args.out.join(format!("{}.json", role.id())), a.to_text()).map_err(|e| e.to_string())?;
        if index.is_some() {
            std::fs::write(args.out.join(format!("{}.txt", role.id())), design_text(&a, &a.name)).map_err(|e| e.to_string())?;
        }
    }
    let _ = writeln!(rep, "\nSummary: {unfound} model(s) without an item row, {ambiguous} ambiguous (first row by id taken).");
    let _ = writeln!(
        rep,
        "Order inside a pair (MT/OT, H1/H2, M1/M2, R1/R2) is a hypothesis: the spawn order{}.",
        if args.first.is_empty() { String::new() } else { format!(", with {} first", args.first.join(", ")) }
    );
    std::fs::write(args.out.join("rapport.txt"), &rep).map_err(|e| e.to_string())?;
    Ok(rep)
}

fn slot_name(s: CharaSlot) -> &'static str {
    match s {
        CharaSlot::Head => "Head",
        CharaSlot::Body => "Body",
        CharaSlot::Hands => "Hands",
        CharaSlot::Legs => "Legs",
        CharaSlot::Feet => "Feet",
        CharaSlot::Ears => "Ears",
        CharaSlot::Neck => "Neck",
        CharaSlot::Wrists => "Wrists",
        CharaSlot::RightRing => "RFinger",
        CharaSlot::LeftRing => "LFinger",
    }
}
