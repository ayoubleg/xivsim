//! The looks of the party members, read from a replay of the game's own recorder: a file of timed network frames, one of which, sent when a
//! player character appears, carries the whole appearance (docs/tech/chara-import.md, section "Replay").
//!
//! **File layout** (found on the files of the game version of 02/12/2026, checked by walking a whole 50 MB file without a break):
//! - a header of `0x400` bytes starting with the ASCII tag `FFXIVREPLAY` and a zero byte (a table of chunks follows the tag; it is not used here);
//! - then frames to the end of the file, each `u16 opcode, u16 data length, u32 time (ms from the start of the recording), u32 object id`
//!   (all little-endian, 12 bytes) followed by `data length` bytes. The numbers of the opcodes change with each version of the game.
//!
//! **The spawn frame of a player** (opcode 209, data length 664 on that version; object id `0x1xxxxxxx` = a player character). The opcode is
//! *not* relied upon: a frame is taken for a player spawn when its data holds, at the same place, a name field followed by a block that is
//! a well-formed 26-byte customisation (race 1..8, gender 0/1, body type 1/3/4, clan of that race, ...). Everything else is read at fixed
//! distances before that block (constants of [`LAYOUT`]; found on that version by aligning one character's known bytes, then checked on
//! the 8 characters of a party):
//!
//! | from the block | what |
//! |---|---|
//! | -578 / -570 | main hand / off hand: `u16 set, u16 weapon type, u16 variant, u8 dye, u8 dye 2` |
//! | -476 / -475 | level / job (`u8` each) |
//! | -510 | the display flags (`u32`); bit [`HAT_HIDDEN`] = head gear hidden |
//! | -86 | ten pieces `u16 set, u8 variant, u8 dye`: head, body, hands, legs, feet, ears, neck, wrists, right ring, left ring |
//! | -46 | ten bytes: the second dye of those ten pieces |
//! | -32 | the name, 32 bytes, UTF-8, zero padded (read only when asked for) |
//! | 0 | the 26 customisation bytes (docs/tech/chara-import.md section 1) |
//!
//! Not found in that frame (so not read): glasses, the visor and weapon display switches, the Viera ears switch, whether the weapon is
//! sheathed (the bytes that split the party like the exports' sheathed weapons are the source ids of status effects).
//!
//! The same data comes again in later frames (the characters are drawn again as non-player objects when a phase of the fight copies them):
//! only the first frame of each player object is used and the others are not looked at; a second spawn of the same object that differs is
//! reported in [`ReplayLooks::notes`]. The names are never put in a structure unless [`ReadOptions::keep_names`] is set.

use serde_json::Map;

use crate::appearance::{Appearance, Extras, Piece, Weapon};
use crate::chara::{CharaCustomize, CharaSlot};
use crate::{FormatError, Result};

const F: &str = "replay";

/// Tag at the start of a replay file.
pub const MAGIC: &[u8; 11] = b"FFXIVREPLAY";
/// Where the frames start on the version of the game that was checked; [`frames_start`] looks for them elsewhere when it fails.
pub const HEADER_LEN: usize = 0x400;
/// Bytes of a frame before its data.
pub const FRAME_HEAD: usize = 12;

/// Distances, in bytes before the first customisation byte, of the other fields of a player spawn frame (see the module documentation).
pub struct Layout {
    pub main_hand: usize,
    pub off_hand: usize,
    pub level: usize,
    pub job: usize,
    pub equipment: usize,
    pub dyes2: usize,
    pub name: usize,
    /// the `u32` of display flags of the spawn frame ([`HAT_HIDDEN`])
    pub display_flags: usize,
}

/// Bit of the display flags that is set when the character's head gear is hidden. Found by ground truth, not by a table: of the eight
/// characters of the checked recording, exactly the three whose Meddle export has no head model (head gear hidden in the game) have it set
/// and the five that show their head gear have it clear, and the same three (and no other bit but two that fit nothing known) split that
/// way inside the dword that sits where the spawn structure of the game keeps its display flags. Other bits of the dword (0x20 on all,
/// 0x80, 0x800) were not matched with anything: the visor, the weapon and the Viera ears switches are not read.
pub const HAT_HIDDEN: u32 = 0x40;

/// The distances found on the game version of 02/12/2026.
pub const LAYOUT: Layout = Layout { main_hand: 578, off_hand: 570, level: 476, job: 475, equipment: 86, dyes2: 46, name: 32, display_flags: 510 };

/// One frame of the file.
#[derive(Clone, Copy, Debug)]
pub struct Frame<'a> {
    pub opcode: u16,
    pub time_ms: u32,
    pub object: u32,
    pub data: &'a [u8],
}

/// What to read besides the looks.
#[derive(Clone, Copy, Debug, Default)]
pub struct ReadOptions {
    /// Also read the character names (private data of other players: left out by default and never written to a log by this module).
    pub keep_names: bool,
}

/// A party member as the spawn frame gives it.
#[derive(Clone, Debug)]
pub struct ReplayPlayer {
    /// the object id of the character in this recording (changes with every recording)
    pub object: u32,
    /// time of the spawn frame, in ms from the start of the recording
    pub spawn_ms: u32,
    /// row of the game's `ClassJob` sheet
    pub job: u8,
    pub level: u8,
    /// the complete look: customisation, ten pieces, two weapons, dyes (the pieces carry no item id: `item` = 0)
    pub appearance: Appearance,
    /// only with [`ReadOptions::keep_names`]; never logged
    pub name: Option<String>,
}

/// The party members of a recording, in spawn order.
#[derive(Clone, Debug, Default)]
pub struct ReplayLooks {
    pub players: Vec<ReplayPlayer>,
    /// opcode and data length of the frame the players were read from
    pub spawn_frame: Option<(u16, usize)>,
    /// what was seen and is worth knowing (a player spawned twice with a different look, a frame that did not fit)
    pub notes: Vec<String>,
}

/// The frames of a replay file, from the start of the recorded data to the last whole frame.
pub fn frames(bytes: &[u8]) -> Result<Vec<Frame<'_>>> {
    if bytes.len() < 12 || &bytes[..MAGIC.len()] != MAGIC {
        return Err(FormatError::invalid(F, "not a replay file (the tag FFXIVREPLAY is missing)"));
    }
    let start = frames_start(bytes).ok_or_else(|| FormatError::invalid(F, "no chain of frames found after the header"))?;
    let mut out = Vec::new();
    let mut at = start;
    while let Some((f, next)) = frame_at(bytes, at) {
        out.push(f);
        at = next;
    }
    Ok(out)
}

fn frame_at(b: &[u8], at: usize) -> Option<(Frame<'_>, usize)> {
    let head = b.get(at..at + FRAME_HEAD)?;
    let opcode = u16::from_le_bytes([head[0], head[1]]);
    let len = u16::from_le_bytes([head[2], head[3]]) as usize;
    if opcode == 0 || len > 0x4000 {
        return None;
    }
    let data = b.get(at + FRAME_HEAD..at + FRAME_HEAD + len)?;
    let time_ms = u32::from_le_bytes([head[4], head[5], head[6], head[7]]);
    let object = u32::from_le_bytes([head[8], head[9], head[10], head[11]]);
    Some((Frame { opcode, time_ms, object, data }, at + FRAME_HEAD + len))
}

/// Whether `need` frames chain from `at` (or the chain runs exactly to the end of the file, for a short recording).
fn chains(b: &[u8], mut at: usize, need: usize) -> bool {
    let mut n = 0;
    while n < need {
        let Some((_, next)) = frame_at(b, at) else { return false };
        at = next;
        n += 1;
        if at == b.len() {
            return true;
        }
    }
    true
}

/// Where the frames start: [`HEADER_LEN`] when a chain of frames starts there, else the first 4-aligned place after the tag where 64 frames chain.
pub fn frames_start(b: &[u8]) -> Option<usize> {
    if chains(b, HEADER_LEN, 16) {
        return Some(HEADER_LEN);
    }
    (0x20..b.len().min(0x4000)).step_by(4).find(|&s| chains(b, s, 64))
}

fn plausible_customize(c: &[u8]) -> bool {
    let (race, gender, body, height, clan) = (c[0], c[1], c[2], c[3], c[4]);
    (1..=8).contains(&race)
        && gender <= 1
        && matches!(body, 1 | 3 | 4)
        && height <= 100
        && (clan == race * 2 - 1 || clan == race * 2)
        && (1..=0x7f).contains(&c[5])
        && c[6] != 0
}

/// A zero-padded UTF-8 name of 32 bytes: text, then zeros only.
fn plausible_name(n: &[u8]) -> bool {
    let end = n.iter().position(|b| *b == 0).unwrap_or(n.len());
    end > 0 && end < n.len() && n[end..].iter().all(|b| *b == 0) && std::str::from_utf8(&n[..end]).is_ok_and(|s| s.chars().all(|c| !c.is_control()))
}

/// The offset of the customisation block in the data of a spawn frame, found by its content.
pub fn find_customize(data: &[u8]) -> Option<usize> {
    let first = LAYOUT.main_hand.max(LAYOUT.name);
    (first..data.len().saturating_sub(25)).find(|&i| plausible_customize(&data[i..i + 26]) && plausible_name(&data[i - LAYOUT.name..i]))
}

fn weapon(w: &[u8]) -> Option<Weapon> {
    let set = u16::from_le_bytes([w[0], w[1]]);
    (set != 0).then(|| Weapon { item: 0, set, kind: u16::from_le_bytes([w[2], w[3]]), variant: u16::from_le_bytes([w[4], w[5]]), dye: w[6], dye2: w[7], unknown: Map::new() })
}

/// The slots of the ten pieces of a spawn frame, in the order of the frame.
pub const PIECE_SLOTS: [CharaSlot; 10] = [
    CharaSlot::Head,
    CharaSlot::Body,
    CharaSlot::Hands,
    CharaSlot::Legs,
    CharaSlot::Feet,
    CharaSlot::Ears,
    CharaSlot::Neck,
    CharaSlot::Wrists,
    CharaSlot::RightRing,
    CharaSlot::LeftRing,
];

/// Reads one spawn frame given where its customisation block is. `None` when the other fields do not fit the data or are not plausible.
pub fn parse_spawn(data: &[u8], at: usize, opts: ReadOptions) -> Option<(u8, u8, Appearance, Option<String>)> {
    let l = &LAYOUT;
    if at < l.main_hand || at + 26 > data.len() {
        return None;
    }
    let (level, job) = (data[at - l.level], data[at - l.job]);
    if !(1..=100).contains(&level) || !(1..=60).contains(&job) {
        return None;
    }
    let mut c = [0u8; 26];
    c.copy_from_slice(&data[at..at + 26]);
    let mut a = Appearance { customize: CharaCustomize::from_bytes(&c), ..Appearance::default() };
    for (i, slot) in PIECE_SLOTS.iter().enumerate() {
        let p = &data[at - l.equipment + i * 4..][..4];
        let piece = Piece { item: 0, set: u16::from_le_bytes([p[0], p[1]]), variant: p[2] as u16, dye: p[3], dye2: data[at - l.dyes2 + i], unknown: Map::new() };
        if !piece.is_empty() {
            a.set_piece(*slot, Some(piece));
        }
    }
    a.main_hand = weapon(&data[at - l.main_hand..][..8]);
    a.off_hand = weapon(&data[at - l.off_hand..][..8]);
    let flags = u32::from_le_bytes(data[at - l.display_flags..][..4].try_into().ok()?);
    a.extras = Extras { hat_visible: Some(flags & HAT_HIDDEN == 0), ..Extras::default() };
    let name = opts.keep_names.then(|| {
        let n = &data[at - l.name..at];
        String::from_utf8_lossy(&n[..n.iter().position(|b| *b == 0).unwrap_or(n.len())]).into_owned()
    });
    Some((level, job, a, name))
}

/// The party members of a replay file. A frame is a player spawn when its object id is a player's (`0x1xxxxxxx`) and its data parses as
/// above; the opcode of the first such frame is then the one asked for in the rest of the file.
pub fn read_players(bytes: &[u8], opts: ReadOptions) -> Result<ReplayLooks> {
    let mut out = ReplayLooks::default();
    let mut seen: Vec<(u32, Appearance)> = Vec::new();
    for f in frames(bytes)? {
        if f.object >> 28 != 1 || f.data.len() < LAYOUT.main_hand + 26 {
            continue;
        }
        if let Some(op) = out.spawn_frame {
            if (f.opcode, f.data.len()) != op {
                continue;
            }
        }
        let Some(at) = find_customize(f.data) else { continue };
        let Some((level, job, appearance, name)) = parse_spawn(f.data, at, opts) else {
            out.notes.push(format!("a frame of opcode {} looked like a spawn and did not parse", f.opcode));
            continue;
        };
        out.spawn_frame.get_or_insert((f.opcode, f.data.len()));
        match seen.iter().find(|(o, _)| *o == f.object) {
            Some((_, first)) => {
                if *first != appearance {
                    out.notes.push(format!("the object {:#x} spawns again at {} ms with another look; the first one is kept", f.object, f.time_ms));
                }
            }
            None => {
                seen.push((f.object, appearance.clone()));
                out.players.push(ReplayPlayer { object: f.object, spawn_ms: f.time_ms, job, level, appearance, name });
            }
        }
    }
    if out.players.is_empty() {
        return Err(FormatError::invalid(F, "no player spawn frame found (the layout of this game version may differ from the one in the module documentation)"));
    }
    Ok(out)
}

/// The seats of a party of eight.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Role {
    Mt,
    Ot,
    H1,
    H2,
    M1,
    M2,
    R1,
    R2,
}

impl Role {
    pub const ALL: [Role; 8] = [Role::Mt, Role::Ot, Role::H1, Role::H2, Role::M1, Role::M2, Role::R1, Role::R2];

    /// Lower case name used for file names.
    pub fn id(self) -> &'static str {
        match self {
            Role::Mt => "mt",
            Role::Ot => "ot",
            Role::H1 => "h1",
            Role::H2 => "h2",
            Role::M1 => "m1",
            Role::M2 => "m2",
            Role::R1 => "r1",
            Role::R2 => "r2",
        }
    }
}

/// What a job does in a party: tank, healer, melee, ranged (physical or magical, the "R" seats).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum JobKind {
    Tank,
    Healer,
    Melee,
    Ranged,
    Other,
}

/// Abbreviation and kind of a `ClassJob` row.
pub fn job_info(job: u8) -> (&'static str, JobKind) {
    use JobKind::*;
    match job {
        1 => ("GLA", Tank),
        2 => ("PGL", Melee),
        3 => ("MRD", Tank),
        4 => ("LNC", Melee),
        5 => ("ARC", Ranged),
        6 => ("CNJ", Healer),
        7 => ("THM", Ranged),
        19 => ("PLD", Tank),
        20 => ("MNK", Melee),
        21 => ("WAR", Tank),
        22 => ("DRG", Melee),
        23 => ("BRD", Ranged),
        24 => ("WHM", Healer),
        25 => ("BLM", Ranged),
        26 => ("ACN", Ranged),
        27 => ("SMN", Ranged),
        28 => ("SCH", Healer),
        29 => ("ROG", Melee),
        30 => ("NIN", Melee),
        31 => ("MCH", Ranged),
        32 => ("DRK", Tank),
        33 => ("AST", Healer),
        34 => ("SAM", Melee),
        35 => ("RDM", Ranged),
        36 => ("BLU", Ranged),
        37 => ("GNB", Tank),
        38 => ("DNC", Ranged),
        39 => ("RPR", Melee),
        40 => ("SGE", Healer),
        41 => ("VPR", Melee),
        42 => ("PCT", Ranged),
        _ => ("???", Other),
    }
}

/// Seats of a party by class: two tanks, two healers, two melee, two ranged (MT OT / H1 H2 / M1 M2 / R1 R2). Inside a pair nothing in the
/// replay says who sits first (the lists of the party that the file holds come in no stable role order), so the order of the spawn frames
/// is used, except that the jobs named in `first` (abbreviations, any case) come first in their pair. Returns, per seat, the index in
/// `players`; an error when the party is not 2 + 2 + 2 + 2.
pub fn assign_roles(players: &[ReplayPlayer], first: &[String]) -> std::result::Result<Vec<(Role, usize)>, String> {
    let kinds = [(JobKind::Tank, Role::Mt, Role::Ot), (JobKind::Healer, Role::H1, Role::H2), (JobKind::Melee, Role::M1, Role::M2), (JobKind::Ranged, Role::R1, Role::R2)];
    let mut out = Vec::new();
    for (kind, a, b) in kinds {
        let mut idx: Vec<usize> = (0..players.len()).filter(|i| job_info(players[*i].job).1 == kind).collect();
        if idx.len() != 2 {
            return Err(format!("{} player(s) of kind {kind:?}, 2 expected", idx.len()));
        }
        let preferred = |i: usize| first.iter().any(|f| f.eq_ignore_ascii_case(job_info(players[i].job).0));
        idx.sort_by_key(|i| (!preferred(*i), players[*i].spawn_ms, *i));
        out.push((a, idx[0]));
        out.push((b, idx[1]));
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A synthetic spawn frame of 664 bytes: the layout of the module documentation, invented values.
    fn spawn(job: u8, race: u8, name: &str, head: (u16, u8, u8, u8)) -> Vec<u8> {
        let at = 626;
        let mut d = vec![0u8; 664];
        d[at - LAYOUT.level] = 80;
        d[at - LAYOUT.job] = job;
        d[at - LAYOUT.main_hand..][..8].copy_from_slice(&[0xeb, 0x07, 5, 0, 2, 0, 3, 4]);
        d[at - LAYOUT.off_hand..][..8].copy_from_slice(&[0x33, 0x08, 1, 0, 1, 0, 0, 0]);
        d[at - LAYOUT.equipment..][..4].copy_from_slice(&[head.0 as u8, (head.0 >> 8) as u8, head.1, head.2]);
        d[at - LAYOUT.equipment + 4..][..4].copy_from_slice(&[0x20, 0, 1, 7]);
        d[at - LAYOUT.dyes2] = head.3;
        d[at - LAYOUT.dyes2 + 1] = 9;
        d[at - LAYOUT.name..][..name.len()].copy_from_slice(name.as_bytes());
        let mut c = [0u8; 26];
        c[0] = race;
        c[1] = 1;
        c[2] = 1;
        c[3] = 40;
        c[4] = race * 2;
        c[5] = 3;
        c[6] = 12;
        c[7] = 0x80;
        c[8] = 150;
        c[25] = 99;
        d[at..at + 26].copy_from_slice(&c);
        d
    }

    fn frame(op: u16, ms: u32, object: u32, data: &[u8]) -> Vec<u8> {
        let mut f = Vec::new();
        f.extend_from_slice(&op.to_le_bytes());
        f.extend_from_slice(&(data.len() as u16).to_le_bytes());
        f.extend_from_slice(&ms.to_le_bytes());
        f.extend_from_slice(&object.to_le_bytes());
        f.extend_from_slice(data);
        f
    }

    fn file(frames: &[Vec<u8>]) -> Vec<u8> {
        let mut b = vec![0u8; HEADER_LEN];
        b[..MAGIC.len()].copy_from_slice(MAGIC);
        for f in frames {
            b.extend_from_slice(f);
        }
        b
    }

    fn party() -> Vec<u8> {
        let jobs = [(33u8, 4u8), (21, 2), (42, 1), (20, 5), (31, 4), (40, 3), (22, 6), (37, 7)];
        let mut fs = vec![frame(962, 0, 0x1000_0001, &[0; 16])];
        for (i, (job, race)) in jobs.iter().enumerate() {
            fs.push(frame(209, 70 + i as u32, 0x1000_0010 + i as u32, &spawn(*job, *race, &format!("Test Player {i}"), (0x17b6, 1, 33, 37))));
            fs.push(frame(962, 80, 0x1000_0010 + i as u32, &[1; 16]));
        }
        // the same look again as a non-player object, and a short frame of a player
        fs.push(frame(300, 5000, 0x4000_0001, &spawn(33, 4, "Copy", (0x17b6, 1, 33, 37))));
        fs.push(frame(209, 6000, 0x1000_0099, &[0; 100]));
        file(&fs)
    }

    #[test]
    fn the_eight_spawn_frames_are_found_by_content_and_read_field_by_field() {
        let r = read_players(&party(), ReadOptions::default()).unwrap();
        assert_eq!(r.players.len(), 8);
        assert_eq!(r.spawn_frame, Some((209, 664)));
        let p = &r.players[0];
        assert_eq!((p.job, p.level, p.spawn_ms, p.object), (33, 80, 70, 0x1000_0010));
        let a = &p.appearance;
        assert_eq!((a.customize.race, a.customize.tribe, a.customize.gender, a.customize.hair, a.customize.skintone, a.customize.face_paint_color), (4, 8, 1, 12, 150, 99));
        assert!(a.customize.enable_highlights);
        let head = a.piece(CharaSlot::Head).unwrap();
        assert_eq!((head.set, head.variant, head.dye, head.dye2), (0x17b6, 1, 33, 37));
        let body = a.piece(CharaSlot::Body).unwrap();
        assert_eq!((body.set, body.variant, body.dye, body.dye2), (0x20, 1, 7, 9));
        assert!(a.piece(CharaSlot::Hands).is_none());
        let m = a.main_hand.as_ref().unwrap();
        assert_eq!((m.set, m.kind, m.variant, m.dye, m.dye2), (2027, 5, 2, 3, 4));
        let o = a.off_hand.as_ref().unwrap();
        assert_eq!((o.set, o.kind, o.variant), (2099, 1, 1));
    }

    #[test]
    fn a_hidden_head_gear_flag_becomes_a_hidden_hat() {
        let mut shown = spawn(33, 4, "A B", (0x17b6, 1, 0, 0));
        assert_eq!(parse_spawn(&shown, 626, ReadOptions::default()).unwrap().2.extras.hat_visible, Some(true));
        shown[626 - LAYOUT.display_flags] |= 0x20 | 0x80; // other bits of the dword do not hide it
        assert_eq!(parse_spawn(&shown, 626, ReadOptions::default()).unwrap().2.extras.hat_visible, Some(true));
        shown[626 - LAYOUT.display_flags] |= HAT_HIDDEN as u8;
        let a = parse_spawn(&shown, 626, ReadOptions::default()).unwrap().2;
        assert_eq!(a.extras.hat_visible, Some(false));
        // the assembler leaves the head piece out, the design says the hat is not shown
        let c = a.to_chara();
        assert_eq!(c.extras.hat_visible, Some(false));
    }

    #[test]
    fn names_are_read_only_when_asked_for() {
        let b = party();
        assert!(read_players(&b, ReadOptions::default()).unwrap().players.iter().all(|p| p.name.is_none()));
        let r = read_players(&b, ReadOptions { keep_names: true }).unwrap();
        assert_eq!(r.players[3].name.as_deref(), Some("Test Player 3"));
    }

    #[test]
    fn a_second_spawn_with_another_look_is_noted_and_the_first_kept() {
        let mut fs = vec![frame(209, 70, 0x1000_0010, &spawn(33, 4, "A B", (1, 1, 1, 1)))];
        fs.push(frame(209, 900, 0x1000_0010, &spawn(33, 4, "A B", (2, 1, 1, 1))));
        let r = read_players(&file(&fs), ReadOptions::default()).unwrap();
        assert_eq!(r.players.len(), 1);
        assert_eq!(r.players[0].appearance.piece(CharaSlot::Head).unwrap().set, 1);
        assert_eq!(r.notes.len(), 1);
        assert!(!r.notes[0].contains("A B"));
    }

    #[test]
    fn seats_follow_the_jobs_then_the_spawn_order_then_the_preference() {
        let r = read_players(&party(), ReadOptions::default()).unwrap();
        let seats = assign_roles(&r.players, &[]).unwrap();
        let job = |role: Role| r.players[seats.iter().find(|(s, _)| *s == role).unwrap().1].job;
        assert_eq!([job(Role::Mt), job(Role::Ot), job(Role::H1), job(Role::H2)], [21, 37, 33, 40]);
        assert_eq!([job(Role::M1), job(Role::M2), job(Role::R1), job(Role::R2)], [20, 22, 42, 31]);
        let seats = assign_roles(&r.players, &["drg".to_string(), "mch".to_string()]).unwrap();
        let job = |role: Role| r.players[seats.iter().find(|(s, _)| *s == role).unwrap().1].job;
        assert_eq!([job(Role::M1), job(Role::M2), job(Role::R1), job(Role::R2)], [22, 20, 31, 42]);
        assert!(assign_roles(&r.players[..7], &[]).is_err());
    }

    #[test]
    fn the_opcode_may_change_with_the_game_version() {
        let mut fs = Vec::new();
        for i in 0..3u32 {
            fs.push(frame(1234, 70, 0x1000_0020 + i, &spawn(21, 1, "X Y", (5, 1, 0, 0))));
        }
        let r = read_players(&file(&fs), ReadOptions::default()).unwrap();
        assert_eq!((r.players.len(), r.spawn_frame), (3, Some((1234, 664))));
    }

    #[test]
    fn a_file_that_is_not_a_replay_or_has_no_spawn_is_refused() {
        assert!(read_players(b"not a replay at all", ReadOptions::default()).is_err());
        let b = file(&[frame(962, 0, 0x1000_0001, &[0; 16]), frame(962, 1, 0x1000_0001, &[0; 16])]);
        assert!(read_players(&b, ReadOptions::default()).is_err());
    }
}
