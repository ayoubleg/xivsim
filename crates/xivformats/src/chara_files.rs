//! From a [`CharaFile`] to the list of game files a dressed human is made of (race body, face, hair, worn pieces, weapons,
//! skeletons, animations, tables), resolved against the game's own files at run time.
//!
//! These are the rules `tools/collect/NpcHuman.cs` applies at collection time for a dressed NPC (docs/tech/collect.md,
//! "PNJ humains"; docs/tech/render-models.md section 10), ported to Rust so that a file set can be resolved from the game
//! folder without a pack: race lineage from `human.pbd`, race fallback of every file, `.imc` entry of (variant, slot),
//! relative material names -> `material/vNNNN`, own skeletons, resident animations. The only rule that is new here is how
//! a player's race, clan, gender and age give the body code (`CharaFile::body_code`; a collected NPC says it in `ModelChara`).
//! docs/tech/chara-import.md.

use crate::chara::{CharaFile, CharaItem, CharaSlot, CharaWeapon};
use crate::est::EstFile;
use crate::excel::{ColumnType, Language, Sheet};
use crate::gmp::GimmickFile;
use crate::imc::ImcFile;
use crate::mdl::MdlFile;
use crate::pbd::PbdFile;
use crate::{FormatError, GameSource, Result};

pub const HUMAN_PBD: &str = "chara/xls/bonedeformer/human.pbd";
pub const HUMAN_CMP: &str = "chara/xls/charamake/human.cmp";
pub const HUMAN_EQP: &str = "chara/xls/equipmentparameter/equipmentparameter.eqp";
pub const FACE_EST: &str = "chara/xls/charadb/faceskeletontemplate.est";
pub const HAIR_EST: &str = "chara/xls/charadb/hairskeletontemplate.est";
/// The dye templates: the older file, then the newer one (docs/tech/npc-re/stm.md).
pub const DYE_TEMPLATES: [&str; 2] = ["chara/base_material/stainingtemplate.stm", "chara/base_material/stainingtemplate_gud.stm"];
/// The visor parameters of the head sets (docs/tech/npc-re/visor.md).
pub const GIMMICK_GMP: &str = "chara/xls/equipmentparameter/gimmickparameter.gmp";
pub const ATTACH_TYPES: &str = "chara/xls/weapontype/attach.wtd";
pub const MOTION_TYPES: &str = "chara/xls/weapontype/motion.wtd";
/// Race whose resident animations stand in for a race that has none of its own (the players' rule, `collect players`).
pub const FALLBACK_RACE: &str = "c0101";

/// One file of the figure (the `[[npc.part]]` of the pack index).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct HumanPart {
    pub slot: String,
    /// `body`, `face`, `hair`, `tail`, `zear`, `equipment`, `accessory`, `weapon`
    pub kind: &'static str,
    pub mdl: String,
    /// code of the file found (`c0101`, `w0202`)
    pub race_code: String,
    pub set: u32,
    /// weapons: the `bTTTT` folder
    pub weapon_type: Option<u32>,
    pub variant: u32,
    pub imc: String,
    pub imc_material_id: i32,
    pub imc_attribute_mask: Option<u16>,
    /// `VfxId` of the variant's `.imc` entry (0 = no effect of the piece)
    pub imc_vfx_id: u8,
    /// Low nibble of the weapon IMC material animation byte (R32 14044b990).
    /// Zero deliberately disables material.pap, even if a file exists for s0001.
    pub material_animation: u8,
    /// the piece's looped effect file (`vfx_path`) when the id is not 0 and the game has it; docs/tech/chara-import.md section 32
    pub vfx: Option<String>,
    pub materials: Vec<String>,
    /// the two dye numbers of the piece (`Stain`, `Stain2`; 0 = none)
    pub dye: [u8; 2],
}

/// Everything the assembler needs to load the figure.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct HumanFiles {
    /// body code of the wearer (`c0501`)
    pub race: String,
    pub lineage: Vec<String>,
    /// `BNpcCustomize` columns (Lumina names)
    pub customize: Vec<(&'static str, i64)>,
    pub parts: Vec<HumanPart>,
    pub skeletons: Vec<String>,
    pub eid: Option<String>,
    pub atch: Option<String>,
    pub attach_types: Option<String>,
    pub pap_resident: Vec<String>,
    pub pap_fallback: Vec<String>,
    /// attributes left undrawn on top of the IMC masks (`atr_vsr` of a toggled visor, the facial feature groups that are off)
    pub hide_attributes: Vec<String>,
    /// toggled visor of the worn head piece whose `.gmp` entry is active: degrees about the local Z of `j_ex_met_va`, `vb`, `vc`
    pub visor_degrees: Option<[u16; 3]>,
    /// scale of the chest bones `j_mune_l` / `j_mune_r` along their axes (the app fills it from `human.cmp` and the creator's slider range)
    pub bust_scale: Option<[f32; 3]>,
    /// X scale of the ear bones `j_mimi_l` / `j_mimi_r` (races 2 and 3: `ear_muscle_tail_size` through the tail range of `human.cmp`)
    pub ear_scale: Option<f32>,
    /// the tail `n_sippo_b` of races 4, 6 and 7: `s` from byte 21 through `human.cmp`, and whether the bone scales on its three axes
    /// (race 6) or its X axis only (races 4, 7)
    pub tail_scale: Option<(f32, bool)>,
    /// colours that replace the palette indices (docs/tech/chara-import.md section 21)
    pub direct_colors: Option<crate::chara::DirectColors>,
    /// the job the look is forced to (the `"job"` field of its appearance file, a `ClassJob` abbreviation), written into the index
    /// entry so it travels with the description of the figure (docs/tech/pack-format.md section 11)
    pub job: Option<String>,
    /// what could not be resolved or was left out (free text)
    pub notes: Vec<String>,
}

/// The old branch gives no lip tint when the lipstick flag (bit 7 of the `Mouth` byte, `creator::Field::Lipstick`) is off: `LipColor` becomes
/// the sheet's "none" (0). Established by the memory blobs of the eight party players (the game's own shader constants): `Mouth` 0 -> `LipColor`
/// (0, 0, 0, 0) (MT, M1), `Mouth` 128..131 -> the palette entry squared (the other six), docs/tech/chara-import.md section 21.9.
fn no_lip_tint_without_flag(columns: &mut [(&'static str, i64)]) {
    let flag = columns.iter().find(|c| c.0 == "Mouth").map(|c| c.1 & 0x80 != 0).unwrap_or(true);
    // the executable reads the lip byte of a race 7 (Hrothgar) without the flag (`chara_face::legacy_lip`): its byte stays
    let always = columns.iter().find(|c| c.0 == "Race").is_some_and(|c| c.1 == 7);
    if !flag && !always {
        if let Some(c) = columns.iter_mut().find(|c| c.0 == "LipColor") {
            c.1 = 0;
        }
    }
}

fn c4(code: u16) -> String {
    format!("c{code:04}")
}

/// `mt_cRRRRb0001_<x>.mtrl` -> `<x>` (the body skin slots a piece names after the race it was made for).
fn skin_slot(file: &str) -> Option<&str> {
    let r = file.strip_prefix("mt_c")?;
    let (digits, r) = (r.get(..4)?, r.get(4..)?);
    let r = r.strip_prefix("b0001_")?.strip_suffix(".mtrl")?;
    (digits.bytes().all(|b| b.is_ascii_digit()) && !r.is_empty() && r.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())).then_some(r)
}

/// `mt_cRRRRhNNNN_hir_a.mtrl` -> (race code, set letter, set number) for the face / hair / tail / ears sets (`f`, `h`, `t`, `z`).
fn set_of_name(file: &str) -> Option<(u16, char, u16)> {
    let r = file.strip_prefix("mt_c")?;
    let code: u16 = r.get(..4)?.parse().ok()?;
    let letter = r.get(4..5)?.chars().next().filter(|c| matches!(c, 'f' | 'h' | 't' | 'z'))?;
    let id: u16 = r.get(5..9)?.parse().ok()?;
    r.get(9..)?.starts_with('_').then_some((code, letter, id))
}

/// What `TailEarsType` (byte 22, a value of the creator's tail / ear menu) designates.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TailEarsPart {
    /// the race's tail set `t<NNNN>`
    Tail(u32),
    /// the race's long ears set `z<NNNN>`
    Ears(u32),
}

/// The model set of a `TailEarsType` value, by race (`CharaCustomize::race`). Read from the game's creator menu (`Creator::catalog`, the
/// `TailEars` control of every clan) against the model folders of the race code (test `tail_ears_table`, which needs the game): the Miqo'te
/// (race 4) menu offers 1 to 8 and the folders hold `t0001`..`t0008`; the Au Ra (6) and the Hrothgar (7) offer 1 to 4 and hold `t0001`..`t0004`;
/// the Viera (8) offer 1 to 4 and hold `z0001`..`z0004`; the value is the set number. The Elezen and the Lalafel menu (1 to 4) is an ear shape
/// with no model folder, and the Hyur and the Roegadyn have no such menu: no part. Also checked against the model names of the Meddle exports of
/// five of the eight players (Au Ra types 3 and 4, Hrothgar 1, Miqo'te 3: `t0003`, `t0004`, `t0001`, `t0003`).
pub fn tail_ears_part(race: u8, value: u32) -> Option<TailEarsPart> {
    let in_menu = |count: u32| (1..=count).contains(&value);
    match race {
        4 if in_menu(8) => Some(TailEarsPart::Tail(value)),
        6 | 7 if in_menu(4) => Some(TailEarsPart::Tail(value)),
        8 if in_menu(4) => Some(TailEarsPart::Ears(value)),
        _ => None,
    }
}

/// `mt_w0342b0001_a.mtrl` -> (set 342, body 1): the weapon set and body a material file name belongs to.
fn weapon_set_of_name(file: &str) -> Option<(u32, u32)> {
    let r = file.strip_prefix("mt_w")?;
    let set: u32 = r.get(..4)?.parse().ok()?;
    let body: u32 = r.get(5..9)?.parse().ok().filter(|_| r.get(4..5) == Some("b"))?;
    r.get(9..)?.starts_with('_').then_some((set, body))
}

/// IMC entry of a (variant, slot bit): (material id, attribute mask, vfx id, variant was past the count).
fn imc_entry(imc: &ImcFile, bit: u32, variant: u32) -> Option<(u8, u16, u8, bool)> {
    if imc.part_mask >> bit & 1 == 0 {
        return None;
    }
    let rank = (imc.part_mask & ((1u16 << bit) - 1)).count_ones() as usize;
    let clamped = variant > imc.count as u32;
    let e = imc.variant(rank, variant as usize)?;
    Some((e.material_id, e.attribute_mask(), e.vfx_id, clamped))
}

/// The face's feature groups the byte `Customize[12]` (`FacialFeatures`) turns off. The game's two mask builders (`FUN_140448f90`,
/// `FUN_140449470` of the current executable, docs/tech/npc-re/chara-visibility-exe.md section D) clear the group `atr_fv_<letter>` of the
/// face model when bit `i` (0 to 6) of the byte is 0 and leave it drawn when the bit is 1; bit 7 is not read (the legacy tattoo flag).
pub fn hidden_facial_features(byte: u8) -> Vec<String> {
    ('a'..='g').enumerate().filter(|(i, _)| byte >> i & 1 == 0).map(|(_, l)| format!("atr_fv_{l}")).collect()
}

/// The looped effect of a worn piece (`.imc` `VfxId` of its variant, not 0): `chara/<folder>/<letter><set>/vfx/eff/v<letter><id>.avfx`
/// (equipment `ve`, accessories `va`). The game's own format string for monsters (`.../b%04d/vfx/eff/vm%04d.avfx`, docs/tech/model-vfx-trigger.md)
/// is the same family; the paths are checked on the game's files (docs/tech/chara-import.md section 32).
pub fn piece_vfx_path(folder: &str, letter: char, set: u32, id: u8) -> String {
    format!("chara/{folder}/{letter}{set:04}/vfx/eff/v{letter}{id:04}.avfx")
}

/// The looped effect of a weapon (`.imc` `VfxId` of its variant): `chara/weapon/w<set>/obj/body/b<type>/vfx/eff/vw<id>.avfx`.
pub fn weapon_vfx_path(set: u32, ty: u32, id: u8) -> String {
    format!("chara/weapon/w{set:04}/obj/body/b{ty:04}/vfx/eff/vw{id:04}.avfx")
}

struct Ctx<'a, S: GameSource> {
    src: &'a S,
    lineage: Vec<u16>,
    out: HumanFiles,
    /// the `.imc` of the main-hand weapon just resolved: the paired second model has none and follows it ([`paired_vfx_id`])
    main_imc: Option<ImcFile>,
}

/// The effect id of a weapon's variant entry. A weapon in a pair (a main-hand item with a secondary model: the monk's second fist
/// weapon, the dual blades) has a model set of its own but NO `.imc` in the game (`w0392`: model, skeleton, and an effect file
/// `vw0002.avfx` that carries the id the main weapon's `.imc` names for the variant): the second model plays the effect the main
/// weapon's variant entry names. `own` is the model's `.imc` when the game has one (then it alone decides), `main` the main-hand
/// weapon's. docs/tech/chara-import.md section 32.
pub fn paired_vfx_id(own: Option<&ImcFile>, main: Option<&ImcFile>, variant: u32) -> u8 {
    match own {
        Some(i) => imc_entry(i, 0, variant).map_or(0, |e| e.2),
        None => main.and_then(|m| imc_entry(m, 0, variant)).map_or(0, |e| e.2),
    }
}

impl<S: GameSource> Ctx<'_, S> {
    /// The (set, variant) of a row of the `Glasses` sheet: the `u32` column at byte 24 of the row (set = the low 16 bits, variant = the
    /// bits above), checked on the bytes of the game's sheet (docs/tech/npc-re/bust-glasses.md). `None` with a note when the layout or
    /// the row is not what the rule expects.
    fn glasses_model(&mut self, row: u32) -> Option<(u32, u32)> {
        let sheet = match Sheet::load(self.src, "Glasses", Language::English) {
            Ok(s) => s,
            Err(e) => {
                self.out.notes.push(format!("glasses: sheet not read ({e}): not drawn"));
                return None;
            }
        };
        let col = sheet.header.columns.iter().position(|c| c.offset == 24 && c.ty == ColumnType::U32);
        let model = col.and_then(|c| sheet.cell(row, c)).and_then(|c| c.as_u64());
        match model {
            Some(m) => Some(((m & 0xFFFF) as u32, (m >> 16) as u32)),
            None => {
                self.out.notes.push(format!("glasses: row {row} or the model column (u32 at byte 24) is not in the sheet: not drawn"));
                None
            }
        }
    }

    /// One worn piece: its model of the first race of the lineage that has the file, its `.imc` entry (`bit` = the slot's part of the
    /// set's `.imc`), its materials. `shape` = (kind, folder, file letter, file suffix, imc part bit). A missing piece is a note.
    fn piece(&mut self, slot: &str, shape: (&'static str, &str, char, &str, u32), set: u32, variant: u32, dye: [u8; 2]) {
        let (kind, folder, letter, suf, bit) = shape;
        let mut p = HumanPart { slot: slot.into(), kind, set, variant, imc_material_id: -1, dye, ..Default::default() };
        let mut found = None;
        for cd in self.lineage.clone() {
            let path = format!("chara/{folder}/{letter}{set:04}/model/c{cd:04}{letter}{set:04}_{suf}.mdl");
            if self.src.exists(&path) {
                found = Some((path, c4(cd)));
                break;
            }
        }
        let imc_path = format!("chara/{folder}/{letter}{set:04}/{letter}{set:04}.imc");
        match self.src.read(&imc_path).and_then(|b| ImcFile::parse(&b)) {
            Ok(imc) => {
                p.imc = imc_path.clone();
                match imc_entry(&imc, bit, variant) {
                    Some((m, a, vfx, clamped)) => {
                        p.imc_material_id = m as i32;
                        p.imc_attribute_mask = Some(a);
                        if clamped {
                            self.out.notes.push(format!("{}: variant {variant} is past the imc variant count: the default entry is read", p.slot));
                        }
                        p.imc_vfx_id = vfx;
                        if vfx != 0 {
                            let path = piece_vfx_path(folder, letter, set, vfx);
                            if self.src.exists(&path) {
                                p.vfx = Some(path);
                            } else {
                                self.out.notes.push(format!("{}: imc VFX id {vfx}: no file {path}", p.slot));
                            }
                        }
                    }
                    None => self.out.notes.push(format!("{}: no imc part for slot bit {bit} in {imc_path}", p.slot)),
                }
            }
            Err(e) => self.out.notes.push(format!("{}: imc {imc_path}: {e}", p.slot)),
        }
        match found {
            Some((mdl, code)) => {
                p.materials = self.materials(&mdl, p.imc_material_id.max(1) as u32, p.imc_material_id);
                p.race_code = code;
                p.mdl = mdl;
                self.out.parts.push(p);
            }
            None => self.out.notes.push(format!("{}: no model {letter}{set:04}_{suf} for {}", p.slot, self.out.lineage.join(", "))),
        }
    }

    /// Material file of a model's material name (rules of `PackJob.ResolveMaterial`, human lineage set).
    fn material(&self, mdl: &str, name: &str, variant: u32, imc_material: i32) -> Option<String> {
        if !name.starts_with('/') {
            return Some(name.to_string());
        }
        let model_dir = &mdl[..mdl.rfind("/model/")?];
        let file = name.trim_start_matches('/');
        if let Some(slot) = skin_slot(file) {
            for cd in &self.lineage {
                let p = format!("chara/human/c{cd:04}/obj/body/b0001/material/v0001/mt_c{cd:04}b0001_{slot}.mtrl");
                if self.src.exists(&p) {
                    return Some(p);
                }
            }
        }
        if model_dir.starts_with("chara/human/") && model_dir.contains("/obj/face/") {
            let p = format!("{model_dir}/material/{file}");
            if self.src.exists(&p) {
                return Some(p);
            }
        }
        let mut by_variant = None;
        for v in (1..=variant).rev() {
            let p = format!("{model_dir}/material/v{v:04}/{file}");
            if self.src.exists(&p) {
                by_variant = Some(p);
                break;
            }
        }
        if imc_material > 0 {
            let p = format!("{model_dir}/material/v{imc_material:04}/{file}");
            if self.src.exists(&p) {
                return Some(p);
            }
        }
        if by_variant.is_none() && model_dir.starts_with("chara/weapon/") {
            // a weapon whose model names a material of ANOTHER set (the off-hand blade `w0392b0001` asks for `mt_w0342b0001_a`): the
            // set and body ids in the file name say which weapon folder holds it, at the variant of the item (then the imc's, then lower)
            if let Some((set, body)) = weapon_set_of_name(file).filter(|(s, b)| !model_dir.ends_with(&format!("w{s:04}/obj/body/b{b:04}"))) {
                let dir = format!("chara/weapon/w{set:04}/obj/body/b{body:04}/material");
                let wanted = (imc_material > 0).then_some(imc_material as u32).into_iter().chain((1..=variant).rev());
                for v in wanted {
                    let p = format!("{dir}/v{v:04}/{file}");
                    if self.src.exists(&p) {
                        return Some(p);
                    }
                }
            }
        }
        if by_variant.is_some() || !model_dir.starts_with("chara/human/") {
            return by_variant;
        }
        // Human face / hair / tail / ears set whose model names a material of ANOTHER race code (a Lalafel hair whose model asks
        // for `mt_c0201h0153_hir_a`): the code in the file name says which race folder holds it; sets without a variant folder
        // (ears, tails of some races) keep the file next to the model.
        let direct = format!("{model_dir}/material/{file}");
        if self.src.exists(&direct) {
            return Some(direct);
        }
        let (code, letter, id) = set_of_name(file)?;
        let sub = match letter {
            'f' => "face",
            'h' => "hair",
            't' => "tail",
            _ => "zear",
        };
        let dir = format!("chara/human/c{code:04}/obj/{sub}/{letter}{id:04}/material");
        [format!("{dir}/v0001/{file}"), format!("{dir}/{file}")].into_iter().find(|p| self.src.exists(p))
    }

    /// Materials of a model for a variant, in the model's own order, each once.
    fn materials(&mut self, mdl: &str, variant: u32, imc_material: i32) -> Vec<String> {
        let names = match self.src.read(mdl).and_then(|b| MdlFile::parse(&b)) {
            Ok(m) => m.material_names(),
            Err(e) => {
                self.out.notes.push(format!("{mdl}: cannot read the model to list its materials ({e})"));
                return Vec::new();
            }
        };
        let mut list: Vec<String> = Vec::new();
        for name in names {
            match self.material(mdl, &name, variant, imc_material) {
                Some(p) if self.src.exists(&p) => {
                    if !list.contains(&p) {
                        list.push(p)
                    }
                }
                Some(p) => self.out.notes.push(format!("{mdl}: material {p} not found")),
                None => self.out.notes.push(format!("{mdl}: material {name} not found in the game")),
            }
        }
        list
    }

    /// A race body / face / hair / tail set: the file of the first code of the lineage that ships one.
    fn human_set(&mut self, slot: &str, kind: &'static str, sub: &str, letter: char, id: u32, suffixes: &[&str]) -> bool {
        for cd in self.lineage.clone() {
            let found: Vec<String> = suffixes
                .iter()
                .map(|s| format!("chara/human/c{cd:04}/obj/{sub}/{letter}{id:04}/model/c{cd:04}{letter}{id:04}_{s}.mdl"))
                .filter(|p| self.src.exists(p))
                .collect();
            if found.is_empty() {
                continue;
            }
            for mdl in found {
                let materials = self.materials(&mdl, 1, -1);
                self.out.parts.push(HumanPart {
                    slot: slot.into(),
                    kind,
                    mdl,
                    race_code: c4(cd),
                    set: id,
                    weapon_type: None,
                    variant: 1,
                    imc: String::new(),
                    imc_material_id: -1,
                    imc_attribute_mask: None,
                    imc_vfx_id: 0,
                    material_animation: 0,
                    vfx: None,
                    materials,
                    dye: [0, 0],
                });
            }
            return true;
        }
        false
    }

    fn weapon(&mut self, slot: &str, w: CharaWeapon) {
        let (set, ty, variant) = (w.set as u32, w.base as u32, w.variant as u32);
        let dir = format!("chara/weapon/w{set:04}/obj/body/b{ty:04}");
        let mdl = format!("{dir}/model/w{set:04}b{ty:04}.mdl");
        let mut p = HumanPart { slot: slot.into(), kind: "weapon", set, weapon_type: Some(ty), variant, imc_material_id: -1, dye: [w.dye, w.dye2], ..Default::default() };
        let imc_path = format!("{dir}/b{ty:04}.imc");
        let read = self.src.read(&imc_path);
        let paired = slot == "off_hand" && read.is_err() && self.main_imc.is_some();
        if paired {
            // the second model of a pair has no `.imc`: only its effect follows the main weapon's entry (the materials and the
            // attribute mask are not taken from it)
            let vfx = paired_vfx_id(None, self.main_imc.as_ref(), variant);
            p.imc_vfx_id = vfx;
            if vfx != 0 {
                let path = weapon_vfx_path(set, ty, vfx);
                if self.src.exists(&path) {
                    p.vfx = Some(path);
                } else {
                    self.out.notes.push(format!("{slot}: imc VFX id {vfx} of the main weapon: no file {path}"));
                }
            }
        }
        match read.and_then(|b| ImcFile::parse(&b)) {
            Ok(imc) => {
                if slot == "main_hand" {
                    self.main_imc = Some(imc.clone());
                }
                p.imc = imc_path;
                if let Some((m, a, vfx, clamped)) = imc_entry(&imc, 0, variant) {
                    p.material_animation = imc.variant(0, variant as usize).map_or(0, |e| e.material_animation_id & 0x0f);
                    p.imc_material_id = m as i32;
                    p.imc_attribute_mask = Some(a);
                    if clamped {
                        self.out.notes.push(format!("{slot}: variant {variant} is past the imc variant count: the default entry is read"));
                    }
                    p.imc_vfx_id = vfx;
                    if vfx != 0 {
                        let path = weapon_vfx_path(set, ty, vfx);
                        if self.src.exists(&path) {
                            p.vfx = Some(path);
                        } else {
                            self.out.notes.push(format!("{slot}: imc VFX id {vfx}: no file {path}"));
                        }
                    }
                }
            }
            Err(_) if paired => self.out.notes.push(format!("{slot}: no imc {imc_path} (second model of a pair): the effect of the main weapon's entry")),
            Err(e) => self.out.notes.push(format!("{slot}: imc {imc_path}: {e}")),
        }
        if self.src.exists(&mdl) {
            p.materials = self.materials(&mdl, p.imc_material_id.max(1) as u32, p.imc_material_id);
            p.race_code = format!("w{set:04}");
            p.mdl = mdl;
            self.out.parts.push(p);
        } else {
            self.out.notes.push(format!("{slot}: no model {mdl}"));
        }
    }
}

/// Resolves the files of a character. Errors only when the tables every figure needs (`human.pbd`) are unreadable; whatever
/// else is missing is listed in [`HumanFiles::notes`] and the figure is drawn without it.
pub fn resolve<S: GameSource>(src: &S, chara: &CharaFile) -> Result<HumanFiles> {
    resolve_with(src, chara, false)
}

/// [`resolve`], optionally filling the empty body / hands / legs / feet slots with the pieces of set 0 (variant 0), the
/// default underwear the game draws for an empty slot (what a character without equipment shows; see docs/tech/chara-import.md
/// section 6 for what is and is not established about this rule). The head slot stays empty.
pub fn resolve_with<S: GameSource>(src: &S, chara: &CharaFile, default_pieces: bool) -> Result<HumanFiles> {
    let pbd = PbdFile::parse(&src.read(HUMAN_PBD)?)?;
    let mut code = chara.body_code();
    let mut age_note = None;
    if code % 100 != 1 && !src.exists(&format!("chara/human/{0}/skeleton/base/b0001/skl_{0}b0001.sklb", c4(code))) {
        // The game ships body codes `..01` (adult) and `..04` (young, some races only); no race has an `..03` (old) code, and a
        // young code is missing for most races: such a character keeps the adult body (a deduction from the file list, not a table).
        let adult = code - code % 100 + 1;
        age_note = Some(format!("no body {} for this age (the game has no such body code): the adult body {} is used", c4(code), c4(adult)));
        code = adult;
    }
    let mut cx = Ctx { src, lineage: pbd.lineage(code), out: HumanFiles::default(), main_imc: None };
    if pbd.deformer(code).is_none() {
        cx.out.notes.push(format!("race code {} is not in {HUMAN_PBD}: no race lineage, only its own files are looked for", c4(code)));
    }
    cx.out.notes.extend(age_note);
    cx.out.race = c4(code);
    cx.out.lineage = cx.lineage.iter().map(|c| c4(*c)).collect();
    cx.out.customize = chara.bnpc_columns();
    cx.out.direct_colors = chara.direct_colors.filter(|d| !d.is_empty());
    // The 8.0 bytes 26..55 go to the assembler only when the game files are the 8.0 ones (the `CMTLooks2` creator sheet, the same
    // test the creator catalogue uses) and byte 26 takes the executable's extended branch (docs/tech/npc-re/chara-8.0-shaders.md
    // section 5). Without both, the table has the 26 old columns and the figure is drawn as before.
    // Generations (docs/tech/npc-re/chara-8.0.md section 12): a legacy appearance on 8.0 files keeps the old branch (face paint colour
    // index moved), an 8.0 one on the files of the game before 8.0 is drawn from its first 26 bytes with a note; the saved
    // appearance is never touched.
    let eight_source = src.exists("exd/cmtlooks2.exh");
    let saved = chara.customize.to_bytes_56();
    let bytes = crate::chara_legacy::representation(&saved, eight_source);
    if bytes != saved {
        if !eight_source {
            cx.out.notes.push(crate::chara_legacy::FALLBACK_NOTE.to_string());
        }
        for (i, col) in cx.out.customize.iter_mut().enumerate() {
            col.1 = bytes[i] as i64;
        }
    }
    if bytes[26] == 0 {
        no_lip_tint_without_flag(&mut cx.out.customize);
    }
    if bytes[26] != 0 && eight_source {
        cx.out.customize.extend(crate::chara_ext::COLUMNS.iter().zip(&bytes[26..]).map(|(n, v)| (*n, *v as i64)));
    }
    let c = &chara.customize;
    let (mut face, hair, extra1) = (c.head as u32, c.hair as u32, c.tail_ears_type as u32);
    // The second clan of every race (even clan number: Highlander, Duskwight, Keeper of the Moon, Hellsguard, Xaela, Lost, Veena)
    // has its faces at `byte + 100` (`f0101`..): the menus of both clans list 1..4 (docs/tech/chara-import.md 12.13). A face number
    // already past 100 (a collected NPC) is a model number and stays; the shifted set is used only when the lineage ships it.
    // Not for a Hrothgar: the replay's Lost female (tribe 14, `Head` 8) wears `f0008` in the game's own export (chara-import.md 21.4).
    if c.tribe != 0 && c.tribe % 2 == 0 && face < 100 && c.race != 7 {
        let shifted = face + 100;
        if cx.lineage.iter().any(|cd| cx.src.exists(&format!("chara/human/c{cd:04}/obj/face/f{shifted:04}/model/c{cd:04}f{shifted:04}_fac.mdl"))) {
            face = shifted;
        }
    }

    // ---- body / face / hair (+ tail or ears)
    if !cx.human_set("body", "body", "body", 'b', 1, &["top"]) {
        cx.out.notes.push(format!("no body model for {} or its lineage", c4(code)));
    }
    if !cx.human_set("face", "face", "face", 'f', face, &["fac", "iri", "etc"]) {
        cx.out.notes.push(format!("no face model f{face:04} for {} or its lineage", c4(code)));
    }
    if !cx.human_set("hair", "hair", "hair", 'h', hair, &["hir"]) {
        cx.out.notes.push(format!("no hair model h{hair:04} for {} or its lineage", c4(code)));
    }
    if extra1 != 0 {
        // `TailEarsType` is the value of the creator's tail / ear menu; its model set follows the race ([`tail_ears_part`]). The other
        // races read the byte as a menu position (ear shape of the Elezen and the Lalafel, nothing for the others): no set exists.
        // the design's `VieraEars.Show` = false leaves the long ears out (docs/tech/npc-re/bust-glasses.md: the sheet of the plugin only names the switch)
        let ears_hidden = chara.extras.viera_ears_visible == Some(false) && c.race == 8;
        if ears_hidden {
            cx.out.notes.push("ears: the Viera ears are hidden by the design".into());
        }
        match tail_ears_part(c.race, extra1) {
            Some(TailEarsPart::Tail(set)) => {
                cx.human_set("tail", "tail", "tail", 't', set, &["til"]);
            }
            Some(TailEarsPart::Ears(set)) if !ears_hidden => {
                cx.human_set("ears", "zear", "zear", 'z', set, &["zer"]);
            }
            _ => {}
        }
    }

    // ---- worn armour and accessories
    for slot in CharaSlot::ALL {
        let item = match chara.item(slot) {
            Some(i) => i,
            None if default_pieces && slot.is_armour() && slot != CharaSlot::Head => CharaItem::default(),
            None => continue,
        };
        if !slot.is_armour() && item.is_empty() {
            // an empty accessory slot has no model (there is no set 0 of accessories)
            continue;
        }
        if slot == CharaSlot::Head && chara.extras.hat_visible == Some(false) {
            // the design hides the head piece (the plugin's `Hat.Show`): the head stays bare and the hair is not covered
            cx.out.notes.push("head: the head piece is hidden by the design".into());
            continue;
        }
        // folder, file letter, file suffix and the part of the set's `.imc` of each slot (Penumbra `ImcFile.PartIndex`: the head and
        // the ears share part 0, the body and the neck part 1, the hands and the wrists 2, the legs and the right ring 3, the feet
        // and the left ring 4; the part masks of the game's accessory sets are checked by the app tests)
        let (kind, folder, letter, suf, bit) = match slot {
            CharaSlot::Head => ("equipment", "equipment", 'e', "met", 0),
            CharaSlot::Body => ("equipment", "equipment", 'e', "top", 1),
            CharaSlot::Hands => ("equipment", "equipment", 'e', "glv", 2),
            CharaSlot::Legs => ("equipment", "equipment", 'e', "dwn", 3),
            CharaSlot::Feet => ("equipment", "equipment", 'e', "sho", 4),
            CharaSlot::Ears => ("accessory", "accessory", 'a', "ear", 0),
            CharaSlot::Neck => ("accessory", "accessory", 'a', "nek", 1),
            CharaSlot::Wrists => ("accessory", "accessory", 'a', "wrs", 2),
            CharaSlot::RightRing => ("accessory", "accessory", 'a', "rir", 3),
            CharaSlot::LeftRing => ("accessory", "accessory", 'a', "ril", 4),
        };
        cx.piece(slot.index_name(), (kind, folder, letter, suf, bit), item.base as u32, item.variant as u32, [item.dye, item.dye2]);
    }
    // ---- glasses (the bonus slot): the model of a row of the `Glasses` sheet, or one given directly; filed as equipment with the
    // head's file suffix, never dyed (docs/tech/npc-re/bust-glasses.md section 3)
    if let Some(g) = chara.extras.glasses.filter(|g| g.row != 0 || g.set != 0) {
        let model = if g.row != 0 { cx.glasses_model(g.row) } else { Some((g.set as u32, g.variant as u32)) };
        if let Some((set, variant)) = model.filter(|(set, _)| *set != 0) {
            cx.piece("glasses", ("equipment", "equipment", 'e', "met", 0), set, variant, [0, 0]);
        }
    }
    // ---- weapons (the design's `Weapon.Show` = false draws none)
    if chara.extras.weapon_visible == Some(false) {
        cx.out.notes.push("weapons: hidden by the design".into());
    } else {
        if let Some(w) = chara.main_hand.filter(|w| !w.is_empty()) {
            cx.weapon("main_hand", w);
        }
        if let Some(w) = chara.off_hand.filter(|w| !w.is_empty()) {
            cx.weapon("off_hand", w);
        }
    }

    // ---- skeletons, attach tables, resident animations
    let sk = |rel: &str| format!("chara/human/{}/skeleton/{rel}", c4(code));
    let base = sk(&format!("base/b0001/skl_{}b0001.sklb", c4(code)));
    if src.exists(&base) {
        cx.out.skeletons.push(base);
    } else {
        cx.out.notes.push(format!("no body skeleton {base}"));
    }
    // face and hair skeletons: the skeleton NUMBER comes from the game's extra skeleton tables (`est.rs`), not from the set number
    for (kind, id, tag, table) in [("face", face, 'f', FACE_EST), ("hair", hair, 'h', HAIR_EST)] {
        let est = match src.read(table).and_then(|b| EstFile::parse(&b)) {
            Ok(t) => t,
            Err(e) => {
                cx.out.notes.push(format!("{table}: {e}: no {kind} skeleton"));
                continue;
            }
        };
        let Some((cd, n)) = cx.lineage.iter().find_map(|cd| est.skeleton(*cd, id as u16).map(|n| (*cd, n))) else {
            cx.out.notes.push(format!("{table} has no entry for {kind} {id} of {}: no {kind} skeleton", cx.out.lineage.join(", ")));
            continue;
        };
        let p = format!("chara/human/{0}/skeleton/{kind}/{tag}{n:04}/skl_{0}{tag}{n:04}.sklb", c4(cd));
        if src.exists(&p) {
            cx.out.skeletons.push(p);
        } else if n != 1 {
            cx.out.notes.push(format!("no {kind} skeleton {p} (number {n} of {table})"));
        }
    }
    let tails: Vec<(String, u32)> = cx.out.parts.iter().filter(|p| p.kind == "tail" || p.kind == "zear").map(|p| (p.kind.to_string(), p.set)).collect();
    for (kind, set) in tails {
        let tag = if kind == "tail" { 't' } else { 'z' };
        let p = sk(&format!("{kind}/{tag}{set:04}/skl_{}{tag}{set:04}.sklb", c4(code)));
        // no race ships a tail or ears skeleton file (probed on the game files): when one exists it is used
        if src.exists(&p) {
            cx.out.skeletons.push(p);
        }
    }
    let own: Vec<String> = cx
        .out
        .parts
        .iter()
        .filter(|p| p.kind == "equipment")
        .map(|p| {
            // own skeleton of a piece (skirt, cape): chara/equipment/<set>/skeleton/<slot suffix>/s0001
            let suf = p.mdl.rsplit('/').next().unwrap_or("").trim_end_matches(".mdl").rsplit('_').next().unwrap_or("").to_string();
            format!("chara/equipment/e{0:04}/skeleton/{suf}/s0001/skl_{1}e{0:04}s0001.sklb", p.set, p.race_code)
        })
        .collect();
    for p in own {
        if src.exists(&p) {
            cx.out.skeletons.push(p);
        }
    }
    // the worn head piece: its skeleton holds the visor bones (`chara/human/<body>/skeleton/met/m<set>`, docs/tech/npc-re/visor.md
    // section 3), and a toggled visor hides `atr_vsr` and turns those bones by the angles of the set's `.gmp` entry
    if let Some(head) = cx.out.parts.iter().find(|p| p.kind == "equipment" && p.slot == "head").map(|p| p.set) {
        let found = std::iter::once(code).chain(cx.lineage.clone()).map(|cd| format!("chara/human/{0}/skeleton/met/m{head:04}/skl_{0}m{head:04}.sklb", c4(cd))).find(|p| src.exists(p));
        if let Some(p) = found {
            cx.out.skeletons.push(p);
        }
        if chara.extras.visor_toggled == Some(true) {
            cx.out.hide_attributes.push("atr_vsr".into());
            match src.read(GIMMICK_GMP).and_then(|b| GimmickFile::parse(&b)) {
                Ok(g) => {
                    let v = g.visor(head);
                    if v.enabled && v.degrees != [0, 0, 0] {
                        cx.out.visor_degrees = Some(v.degrees);
                        cx.out.notes.push(format!("visor of head set {head}: bones turned by {:?} degrees, atr_vsr hidden", v.degrees));
                    } else {
                        cx.out.notes.push(format!("visor of head set {head}: {}, atr_vsr hidden", if v.enabled { "no rotation" } else { "no active entry in the gimmick file" }));
                    }
                }
                Err(e) => cx.out.notes.push(format!("{GIMMICK_GMP}: {e}: the visor bones are not turned")),
            }
        }
    } else if chara.extras.visor_toggled == Some(true) {
        cx.out.notes.push("visor: no head piece is worn, nothing to toggle".into());
    }
    // facial features: the group `atr_fv_<a..g>` is drawn when its bit of the features byte is set (docs/tech/npc-re/bust-glasses.md section 4)
    cx.out.hide_attributes.extend(hidden_facial_features(c.facial_features));
    // attribute groups a source says are off (a Meddle export lists the enabled ones per model: chara-import.md 21)
    for a in &chara.extras.hidden_attributes {
        if !cx.out.hide_attributes.contains(a) {
            cx.out.hide_attributes.push(a.clone());
        }
    }
    let eid = sk(&format!("base/b0001/eid_{}b0001.eid", c4(code)));
    if src.exists(&eid) {
        cx.out.eid = Some(eid);
    }
    for n in ["idle", "move_a", "move_b"] {
        let own = format!("chara/human/{}/animation/a0001/bt_common/resident/{n}.pap", c4(code));
        let fb = format!("chara/human/{FALLBACK_RACE}/animation/a0001/bt_common/resident/{n}.pap");
        if src.exists(&own) {
            cx.out.pap_resident.push(own);
        } else if src.exists(&fb) {
            cx.out.pap_fallback.push(fb);
        } else {
            cx.out.notes.push(format!("no resident pap {n} for {} or {FALLBACK_RACE}", c4(code)));
        }
    }
    let ded = format!("chara/human/{}/animation/a0001/bt_common/pc_contentsaction/ded.pap", c4(code));
    let ded_fb = format!("chara/human/{FALLBACK_RACE}/animation/a0001/bt_common/pc_contentsaction/ded.pap");
    if src.exists(&ded) {
        cx.out.pap_resident.push(ded);
    } else if src.exists(&ded_fb) {
        cx.out.pap_fallback.push(ded_fb);
    }
    // the clips of the drawn weapon: `bt_<main>_<off>/resident/{idle,move_a,move_b}.pap` of the base race, the folder from the weapon type
    // table `motion.wtd` (main = the main-hand set's type, off = the off-hand set's type, else `emp`; the first folder that exists;
    // docs/tech/animation.md section 2.2). They hold the `cbbm_*` clips the export carries; the figure keeps its own pose until they play.
    if let Some(main) = cx.out.parts.iter().find(|p| p.kind == "weapon" && p.slot == "main_hand").map(|p| p.set) {
        let off = cx.out.parts.iter().find(|p| p.kind == "weapon" && p.slot == "off_hand").map(|p| p.set);
        match src.read(MOTION_TYPES).and_then(|b| crate::weapon::WeaponTypes::parse(&b)) {
            Ok(types) => {
                let folders = types.drawn_folders(main, off);
                let paps = crate::weapon::drawn_paps(FALLBACK_RACE, &folders, &|p| src.exists(p));
                if paps.is_empty() {
                    cx.out.notes.push(format!("no drawn-weapon clip folder among {folders:?}"));
                }
                cx.out.pap_fallback.extend(paps);
            }
            Err(e) => cx.out.notes.push(format!("{MOTION_TYPES}: {e}: no drawn-weapon clips")),
        }
    }
    if cx.out.parts.iter().any(|p| p.kind == "weapon") {
        if src.exists(ATTACH_TYPES) {
            cx.out.attach_types = Some(ATTACH_TYPES.into());
        } else {
            cx.out.notes.push(format!("no weapon type table {ATTACH_TYPES}"));
        }
        let atch = format!("chara/xls/attachoffset/{}.atch", c4(code));
        if src.exists(&atch) {
            cx.out.atch = Some(atch);
        } else {
            cx.out.notes.push(format!("no attach table {atch}: the weapons keep the default hand bone"));
        }
    }
    for t in [HUMAN_CMP, HUMAN_EQP] {
        if !src.exists(t) {
            return Err(FormatError::NotFound(t.into()));
        }
    }
    Ok(cx.out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tail_ears_type_is_a_menu_value_whose_set_follows_the_race() {
        assert_eq!(tail_ears_part(4, 8), Some(TailEarsPart::Tail(8)), "Miqo'te: eight tails");
        assert_eq!(tail_ears_part(4, 9), None);
        assert_eq!(tail_ears_part(6, 4), Some(TailEarsPart::Tail(4)), "Au Ra");
        assert_eq!(tail_ears_part(7, 1), Some(TailEarsPart::Tail(1)), "Hrothgar");
        assert_eq!(tail_ears_part(7, 5), None);
        assert_eq!(tail_ears_part(8, 3), Some(TailEarsPart::Ears(3)), "Viera ears, not a tail");
        for race in [1, 2, 3, 5] {
            assert_eq!(tail_ears_part(race, 2), None, "race {race}: the byte is a menu position, no model set");
        }
        assert_eq!(tail_ears_part(6, 0), None);
    }

    #[test]
    fn the_old_branch_has_no_lip_tint_without_the_lipstick_flag() {
        let mut off = vec![("Mouth", 0), ("LipColor", 44)];
        no_lip_tint_without_flag(&mut off);
        assert_eq!(off[1].1, 0);
        let mut on = vec![("Mouth", 131), ("LipColor", 164)];
        no_lip_tint_without_flag(&mut on);
        assert_eq!(on[1].1, 164);
    }

    #[test]
    fn skin_slots_are_read_from_the_file_name() {
        assert_eq!(skin_slot("mt_c0101b0001_a.mtrl"), Some("a"));
        assert_eq!(skin_slot("mt_c0501b0001_b.mtrl"), Some("b"));
        assert_eq!(skin_slot("mt_c0501e0015_top_a.mtrl"), None);
        assert_eq!(skin_slot("mt_c05x1b0001_a.mtrl"), None);
    }

    #[test]
    fn set_materials_name_their_race_folder() {
        assert_eq!(set_of_name("mt_c0201h0153_hir_a.mtrl"), Some((201, 'h', 153)));
        assert_eq!(set_of_name("mt_c1801z0001_a.mtrl"), Some((1801, 'z', 1)));
        assert_eq!(set_of_name("mt_c0801f0001_etc_b.mtrl"), Some((801, 'f', 1)));
        assert_eq!(weapon_set_of_name("mt_w0342b0001_a.mtrl"), Some((342, 1)));
        assert_eq!(weapon_set_of_name("mt_c0801f0001_etc_b.mtrl"), None);
        assert_eq!(set_of_name("mt_c0201b0001_a.mtrl"), None);
        assert_eq!(set_of_name("mt_c0201e0000_top_a.mtrl"), None);
    }

    #[test]
    fn facial_feature_bits_hide_their_letter_and_bit_7_is_not_read() {
        let hidden = |b: u8| hidden_facial_features(b).join(",").replace("atr_fv_", "");
        assert_eq!(hidden(0b0000_1111), "e,f,g", "four traits drawn: a to d");
        assert_eq!(hidden(0b0111_1111), "");
        assert_eq!(hidden(0), "a,b,c,d,e,f,g");
        assert_eq!(hidden(0b1000_0000), hidden(0), "bit 7 changes nothing");
        assert_eq!(hidden(0b1111_1111), "");
        assert_eq!(hidden(0b0001_0101), "b,d,f,g", "bits 0, 2, 4 draw a, c, e");
    }

    #[test]
    fn piece_effect_files_follow_the_set_folder() {
        assert_eq!(weapon_vfx_path(401, 96, 1), "chara/weapon/w0401/obj/body/b0096/vfx/eff/vw0001.avfx");
        assert_eq!(piece_vfx_path("equipment", 'e', 15, 12), "chara/equipment/e0015/vfx/eff/ve0012.avfx");
        assert_eq!(piece_vfx_path("accessory", 'a', 3, 1), "chara/accessory/a0003/vfx/eff/va0001.avfx");
    }

    #[test]
    fn the_second_model_of_a_pair_without_an_imc_plays_the_effect_of_the_main_weapons_entry() {
        // one part (bit 0), 2 variants: (material, decal, attr lo, attr hi, vfx, anim) per entry, default first
        let imc_with = |vfx: [u8; 3]| {
            let mut b = vec![2, 0, 1, 0];
            for v in vfx {
                b.extend_from_slice(&[1, 0, 1, 0, v, 0]);
            }
            ImcFile::parse(&b).unwrap()
        };
        let main = imc_with([0, 0, 2]);
        let own = imc_with([0, 0, 0]);
        assert_eq!(paired_vfx_id(None, Some(&main), 2), 2, "no imc of its own: the main entry of the variant");
        assert_eq!(paired_vfx_id(None, Some(&main), 1), 0);
        assert_eq!(paired_vfx_id(Some(&own), Some(&main), 2), 0, "an imc of its own decides alone");
        assert_eq!(paired_vfx_id(None, None, 2), 0, "no main imc: no effect");
    }

    #[test]
    fn imc_entries_follow_the_part_rank() {
        // 2 variants, parts for bits 1 and 3: entries (material, decal, attr lo, attr hi, vfx, anim) per part, default first
        let mut b = vec![2, 0, 0b1010, 0];
        for (m, a) in [(10u8, 1u8), (11, 2), (20, 3), (21, 4), (30, 5), (31, 6)] {
            b.extend_from_slice(&[m, 0, a, 0, 0, 0]);
        }
        let imc = ImcFile::parse(&b).unwrap();
        assert_eq!(imc_entry(&imc, 0, 1), None, "bit 0 absent");
        assert_eq!(imc_entry(&imc, 1, 1), Some((20, 3, 0, false)));
        assert_eq!(imc_entry(&imc, 3, 2), Some((31, 6, 0, false)));
        assert_eq!(imc_entry(&imc, 3, 0), Some((11, 2, 0, false)), "variant 0 = default");
        assert_eq!(imc_entry(&imc, 1, 9), Some((10, 1, 0, true)), "past the count: default, flagged");
    }
}
