//! Meddle export -> assembler appearance (docs/tech/chara-import.md section 21).
//!
//! The `_blob.json` of a Meddle export of a character describes the character well enough to rebuild it from the game's files: the
//! body code (`GenderRace`), the model paths of the face, hair, tail or ears and the worn pieces, the equipment ids with their two
//! dyes, the weapons (`Attaches`), the active face shapes and attribute groups, the customise colours as the shaders take them, the
//! scale of the skeleton and the pose of the chest bones. [`MeddleLook::parse`] reads all of it without the game; with the game's
//! `human.cmp` and `.imc` files [`MeddleLook::resolve`] turns the colours back into palette indices where the colour is exactly an
//! entry, finds the clan, the height and the chest sliders, and the variant of each weapon.
//!
//! What the blob does not give is listed in [`MeddleLook::unknown`], never guessed.

use serde_json::Value;

use crate::appearance::{Appearance, Piece, Weapon};
use crate::chara::{CharaSlot, DirectColors};
use crate::cmp::{CmpFile, Shared};
use crate::imc::ImcFile;
use crate::meddle::{BlobCharacter, BlobModel};
use crate::{FormatError, GameSource, Result};

const F: &str = "meddle look";

/// Equipment slots in the order of the blob's `EquipmentModelIds` (the game's own order; the two rings are right then left).
const ID_SLOTS: [CharaSlot; 10] =
    [CharaSlot::Head, CharaSlot::Body, CharaSlot::Hands, CharaSlot::Legs, CharaSlot::Feet, CharaSlot::Ears, CharaSlot::Neck, CharaSlot::Wrists, CharaSlot::RightRing, CharaSlot::LeftRing];

/// (race, first clan of the code, gender) of the body code number (`c0101` = 1 ... `c1801` = 18); the second clan of a race that
/// shares its code between two clans (Elezen, Lalafel, Miqo'te, Roegadyn, Au Ra, Hrothgar, Viera) is the next clan number.
fn body_code(n: u32) -> Option<(u8, u8, u8)> {
    let (race, tribe) = match (n + 1) / 2 {
        1 => (1, 1),
        2 => (1, 2),
        3 => (2, 3),
        4 => (4, 7),
        5 => (5, 9),
        6 => (3, 5),
        7 => (6, 11),
        8 => (7, 13),
        9 => (8, 15),
        _ => return None,
    };
    Some((race, tribe, 1 - (n % 2) as u8))
}

/// The two weapons of a look's `Attaches`, as the blob gives them.
#[derive(Clone, Debug, PartialEq)]
pub struct BlobWeapon {
    pub set: u16,
    pub kind: u16,
    /// the `vNNNN` of its material path (the IMC material id, not necessarily the variant number)
    pub material: u16,
    pub dye: u8,
    pub dye2: u8,
}

/// The look read from a blob.
#[derive(Clone, Debug)]
pub struct MeddleLook {
    pub appearance: Appearance,
    /// `Skeleton.Transform.Scale` (the stature factor)
    pub scale: f32,
    /// scale of `j_mune_l` in the exported pose
    pub bust_scale: Option<[f32; 3]>,
    /// the colours of the blob as the shaders take them (the colours the palette indices would give, when `resolve` finds them)
    pub colors: DirectColors,
    pub weapons: Vec<BlobWeapon>,
    /// `MuscleTone` of the customise parameter (the assembler draws 1)
    pub muscle_tone: Option<f32>,
    /// the active shape keys of the face (`shp_brw_c` ...), as the blob lists them
    pub face_shapes: Vec<String>,
    /// what the blob does not give: carried as defaults in the appearance
    pub unknown: Vec<String>,
    /// deductions and disagreements found while reading
    pub notes: Vec<String>,
    /// which colours `resolve` found as palette indices (name, index) and which stay direct
    pub palette: Vec<(String, Option<u8>)>,
}

/// `chara/<kind>/<x>NNNN/...`: the number after the folder letter of `marker` (`/obj/face/f`).
fn set_number(path: &str, marker: &str) -> Option<u16> {
    let at = path.find(marker)? + marker.len();
    path.get(at..at + 4)?.parse().ok()
}

fn is_blob_equipment(m: &BlobModel) -> bool {
    m.path.game_path.starts_with("chara/equipment/") || m.path.game_path.starts_with("chara/accessory/")
}

fn dye_of(v: &Value, k: &str) -> u8 {
    v.get(k).and_then(Value::as_u64).unwrap_or(0).min(255) as u8
}

fn rgb(c: &BlobCharacter, name: &str) -> Option<[f32; 3]> {
    let v = c.customize(name)?;
    (v.len() >= 3).then(|| [v[0], v[1], v[2]])
}

fn rgba(c: &BlobCharacter, name: &str) -> Option<[f32; 4]> {
    let v = c.customize(name)?;
    (v.len() >= 4).then(|| [v[0], v[1], v[2], v[3]])
}

impl MeddleLook {
    /// Reads the text of a `_blob.json`. Needs no game file.
    pub fn parse(text: &str) -> Result<MeddleLook> {
        let json: Value = serde_json::from_str(text.trim_start_matches('\u{feff}')).map_err(|e| FormatError::invalid(F, e.to_string()))?;
        let blob = BlobCharacter::from_json(&json);
        let gr = blob.gender_race.ok_or_else(|| FormatError::invalid(F, "no GenderRace"))?;
        let (race, tribe, gender) = body_code((gr / 100) as u32).ok_or_else(|| FormatError::invalid(F, format!("GenderRace {gr}: not a body code")))?;
        let mut unknown: Vec<String> = Vec::new();
        let mut notes: Vec<String> = Vec::new();
        let mut a = Appearance { name: "meddle".into(), ..Default::default() };
        let c = &mut a.customize;
        c.race = race;
        c.gender = gender;
        c.tribe = tribe;
        c.age = 1;
        unknown.push("age (adult assumed: the body code of the blob has no age digit)".into());

        // face, hair, tail / ears: the numbers of the model paths (the models the export loaded)
        let mut face_shapes = Vec::new();
        let mut fv_bits = 0u8;
        for m in &blob.models {
            let p = m.path.game_path.as_str();
            if let Some(n) = set_number(p, "/obj/face/f") {
                // the second clan of a race has its faces at number + 100 (docs/tech/chara-import.md 12.13)
                if n >= 100 && tribe % 2 == 1 && !matches!(gr / 100, 3 | 4) {
                    c.tribe = tribe + 1;
                }
                c.head = (if n >= 100 { n - 100 } else { n }) as u8;
                if let Some(g) = &m.shape_attribute_group {
                    for (name, bit) in &g.shape_masks {
                        if g.enabled_shape_mask >> bit & 1 == 1 {
                            face_shapes.push(name.clone());
                        }
                    }
                    for (name, bit) in &g.attribute_masks {
                        if let Some(l) = name.strip_prefix("atr_fv_").and_then(|l| l.chars().next()).filter(|l| ('a'..='g').contains(l)) {
                            if g.enabled_attribute_mask >> bit & 1 == 1 {
                                fv_bits |= 1 << (l as u8 - b'a');
                            }
                        }
                    }
                }
            } else if let Some(n) = set_number(p, "/obj/hair/h") {
                c.hair = n.min(255) as u8;
            } else if let Some(n) = set_number(p, "/obj/tail/t").or_else(|| set_number(p, "/obj/zear/z")) {
                c.tail_ears_type = n.min(255) as u8;
            }
        }
        if c.tribe % 2 == 1 && !matches!(gr / 100, 3 | 4) && blob.models.iter().all(|m| set_number(&m.path.game_path, "/obj/face/f").is_none()) {
            notes.push("no face model in the blob: the first clan of the race is assumed".into());
        }
        c.facial_features = fv_bits;
        // attribute groups of the worn models (boot plates, sleeves...): off in the blob = hidden here, unless another model of the blob
        // draws a group of the same name (the assembler hides by name for the whole character)
        let (mut off, mut on) = (Vec::<String>::new(), Vec::<String>::new());
        for m in blob.models.iter().filter(|m| m.path.game_path.contains("/equipment/") || m.path.game_path.contains("/weapon/")) {
            if let Some(g) = &m.shape_attribute_group {
                for (name, bit) in &g.attribute_masks {
                    if g.enabled_attribute_mask >> bit & 1 == 1 { on.push(name.clone()) } else { off.push(name.clone()) }
                }
            }
        }
        off.retain(|n| !on.contains(n));
        off.sort();
        off.dedup();
        a.extras.hidden_attributes = off;
        let c = &mut a.customize;
        // the face shapes: letter number = byte value (proved on the ground-truth design: eyebrows c = 3, eye shape b = 2, mouth b = 2,
        // jaw (cheek) c = 3, no nose shape = 0); the iris shape is the small iris bit of the eye shape byte
        let shape = |prefix: &str| face_shapes.iter().find_map(|s| s.strip_prefix(prefix).and_then(|l| l.chars().next())).map(|l| l as u8 - b'a' + 1).unwrap_or(0);
        c.eyebrows = shape("shp_brw_");
        c.jaw = shape("shp_chk_");
        c.nose = shape("shp_nse_");
        c.eyes = shape("shp_eye_") | if face_shapes.iter().any(|s| s == "shp_irs_a") { 0x80 } else { 0 };
        c.mouth = shape("shp_mth_") | if blob.customize_data.get("LipStick").and_then(Value::as_bool) == Some(true) { 0x80 } else { 0 };
        c.enable_highlights = blob.customize_data.get("Highlights").and_then(Value::as_bool).unwrap_or(false);
        c.face_paint = if blob.customize_data.get("FacePaintReversed").and_then(Value::as_bool) == Some(true) { 0x80 } else { 0 };
        unknown.push("face paint pattern (the decal number is not in the blob; only its colour and weight are)".into());
        unknown.push("sliders that have no model effect in the blob: tail length / muscle (byte 21), `MuscleTone` is carried but not applied".into());
        unknown.push("exact eye shape and mouth variants beyond the active shape keys, voice, wetness".into());

        // equipment: ids, variants and dyes by slot
        let ids = blob.equipment_model_ids.as_array().cloned().unwrap_or_default();
        for (i, slot) in ID_SLOTS.iter().enumerate() {
            let Some(e) = ids.get(i) else { continue };
            let set = e.get("Id").and_then(Value::as_u64).unwrap_or(0) as u16;
            let variant = e.get("Variant").and_then(Value::as_u64).unwrap_or(0) as u16;
            let (dye, dye2) = (dye_of(e, "Stain0"), dye_of(e, "Stain1"));
            if set == 0 && variant == 0 {
                continue;
            }
            a.set_piece(*slot, Some(Piece { item: 0, set, variant, dye, dye2, unknown: Default::default() }));
            let marker = if slot.is_armour() { format!("/equipment/e{set:04}/") } else { format!("/accessory/a{set:04}/") };
            if !blob.models.iter().any(|m| is_blob_equipment(m) && m.path.game_path.contains(&marker)) {
                notes.push(format!("{}: set {set} variant {variant} is in the equipment ids but the export loaded no model for it", slot.field()));
            }
        }
        for m in blob.models.iter().filter(|m| is_blob_equipment(m)) {
            let listed = a.pieces.iter().any(|(_, p)| m.path.game_path.contains(&format!("/e{0:04}/", p.set)) || m.path.game_path.contains(&format!("/a{0:04}/", p.set)));
            if !listed {
                notes.push(format!("{}: loaded by the export but not in the equipment ids", m.path.game_path));
            }
        }
        unknown.push("item ids (only the models are in the blob); glasses; whether the helmet visor is toggled".into());

        // weapons: the attached models under `chara/weapon`, in order (main hand first: deduced from the order of `Attaches`)
        let mut weapons = Vec::new();
        for att in &blob.attaches {
            for m in &att.models {
                let p = m.path.game_path.as_str();
                let (Some(set), Some(kind)) = (set_number(p, "chara/weapon/w"), set_number(p, "/obj/body/b")) else { continue };
                let material = m
                    .materials
                    .iter()
                    .find_map(|mt| {
                        let r = mt.path.resolved();
                        let at = r.find("/material/v")? + "/material/v".len();
                        r.get(at..at + 4)?.parse::<u16>().ok()
                    })
                    .unwrap_or(1);
                weapons.push(BlobWeapon {
                    set,
                    kind,
                    material,
                    dye: m.stain0.as_ref().map_or(0, |s| s.row_id.min(255) as u8),
                    dye2: m.stain1.as_ref().map_or(0, |s| s.row_id.min(255) as u8),
                });
            }
        }
        let weapon = |w: &BlobWeapon| Weapon { item: 0, set: w.set, kind: w.kind, variant: w.material, dye: w.dye, dye2: w.dye2, unknown: Default::default() };
        a.main_hand = weapons.first().map(weapon);
        a.off_hand = weapons.get(1).map(weapon);
        if weapons.len() > 2 {
            notes.push(format!("{} weapon models in the blob: the first two are used", weapons.len()));
        }
        if !weapons.is_empty() {
            unknown.push("which hand holds which weapon (main first by the order of the attaches), the weapon variant (found from the IMC material id by `resolve`)".into());
        }

        // scale and chest
        let scale = blob.skeleton.as_ref().and_then(|s| s.transform.as_ref()).and_then(|t| t.scale.first().copied()).unwrap_or(1.0);
        let bust_scale = blob.skeleton.as_ref().and_then(|s| {
            let p = s.partial_skeletons.first()?;
            let i = p.bone_names.iter().position(|n| n == "j_mune_l")?;
            let t = p.poses.first()?.get(i)?;
            (t.scale.len() == 3).then(|| [t.scale[0], t.scale[1], t.scale[2]])
        });

        let colors = DirectColors {
            skin: rgb(&blob, "SkinColor"),
            lip: rgba(&blob, "LipColor"),
            hair: rgb(&blob, "MainColor"),
            highlight: rgb(&blob, "MeshColor"),
            feature: rgb(&blob, "OptionColor"),
            eye_left: rgb(&blob, "LeftColor"),
            eye_right: rgb(&blob, "RightColor"),
            paint: rgba(&blob, "DecalColor"),
        };
        a.direct_colors = Some(colors).filter(|d| !d.is_empty());
        let muscle_tone = blob.customize("MuscleTone").and_then(|v| v.first().copied());
        Ok(MeddleLook { appearance: a, scale, bust_scale, colors, weapons, muscle_tone, face_shapes, unknown, notes, palette: Vec::new() })
    }

    /// With the game's files: the clan sliders (`Height`, `Bust`) from the scale and the chest pose, the palette index of every colour
    /// that is exactly a palette entry (the direct colour of that entry is then dropped: the index gives it), the variant of each
    /// weapon from its IMC file. `use_indices = false` keeps every colour direct (the indices are still filled in).
    pub fn resolve<S: GameSource>(&mut self, src: &S, use_indices: bool) -> Result<()> {
        let cmp = CmpFile::parse(&src.read("chara/xls/charamake/human.cmp")?)?;
        let gender = self.appearance.customize.gender;
        let near = |a: [f32; 4], b: &[f32], n: usize| (0..n).all(|i| (a[i] - b[i]).abs() < 2e-4);
        let col = self.colors;
        let find = |want: Option<[f32; 4]>, n: usize, get: &dyn Fn(u8) -> [f32; 4]| -> Option<u8> {
            let w = want?;
            (0..=255u8).find(|i| near(get(*i), &w, n))
        };
        let w3 = |x: Option<[f32; 3]>| x.map(|x| [x[0], x[1], x[2], 1.0]);
        // the clan: the face numbers do not always tell it (a Hrothgar of the second clan has faces 5 to 8 like the first), the skin
        // palette does: when the skin colour is in no entry of the clan read from the face but in one of the race's other clan, that
        // clan is taken (not for a Hyur: the body code names the clan)
        let mut tribe = self.appearance.customize.tribe;
        let in_clan = |t: u8| CmpFile::clan(t, gender).and_then(|c| find(w3(col.skin), 3, &|i| cmp.skin(c, i).map_or([9.0; 4], |x| x.shaded())));
        if col.skin.is_some() && in_clan(tribe).is_none() && self.appearance.customize.race != 1 {
            let other = if tribe % 2 == 0 { tribe - 1 } else { tribe + 1 };
            if in_clan(other).is_some() {
                self.notes.push(format!("the skin colour is in the palette of clan {other}, not of clan {tribe} read from the face: clan {other} taken"));
                tribe = other;
                self.appearance.customize.tribe = other;
            }
        }
        let clan = CmpFile::clan(tribe, gender).ok_or_else(|| FormatError::invalid(F, "clan out of range"))?;
        let mut found: Vec<(String, Option<u8>)> = Vec::new();
        let mut direct = col;
        let skin = in_clan(tribe);
        let hair = find(w3(col.hair), 3, &|i| cmp.hair(clan, i).map_or([9.0; 4], |(c, _)| c.shaded()));
        let highlight = find(w3(col.highlight), 3, &|i| cmp.shared(Shared::HairHighlights, i).shaded());
        let eye_l = find(w3(col.eye_left), 3, &|i| cmp.shared(Shared::Eyes, i).shaded());
        let eye_r = find(w3(col.eye_right), 3, &|i| cmp.shared(Shared::Eyes, i).shaded());
        let feature = find(w3(col.feature), 3, &|i| cmp.shared(Shared::FacialFeatures, i).shaded());
        let lip = match col.lip {
            Some(l) if l[3] == 0.0 => Some(0),
            l => find(l, 4, &|i| cmp.shared(Shared::Lips, i).shaded()),
        };
        let paint = find(col.paint, 4, &|i| cmp.shared(Shared::FacePaint, i).shaded());
        let c = &mut self.appearance.customize;
        found.extend([("skin", skin), ("hair", hair), ("highlight", highlight), ("eye_left", eye_l), ("eye_right", eye_r), ("feature", feature)].map(|(n, i)| (n.to_string(), i)));
        // the indices go into the bytes; the direct colours they make redundant are dropped below
        c.skintone = skin.unwrap_or(0);
        c.hair_tone = hair.unwrap_or(0);
        c.highlights = highlight.unwrap_or(0);
        c.l_eye_color = eye_l.unwrap_or(0);
        c.r_eye_color = eye_r.unwrap_or(0);
        c.limbal_eyes = feature.unwrap_or(0);
        c.lips_tone_fur_pattern = lip.unwrap_or(0);
        c.face_paint_color = paint.unwrap_or(0);
        found.push(("lip".into(), lip));
        found.push(("paint".into(), paint));
        if use_indices {
            if skin.is_some() {
                direct.skin = None;
            }
            if hair.is_some() {
                direct.hair = None;
            }
            if highlight.is_some() || !c.enable_highlights {
                // a figure without highlights takes its main colour for both: the direct pair is kept only when no index matches
                if highlight.is_some() {
                    direct.highlight = None;
                }
            }
            if eye_l.is_some() {
                direct.eye_left = None;
            }
            if eye_r.is_some() {
                direct.eye_right = None;
            }
            if feature.is_some() {
                direct.feature = None;
            }
            if lip.is_some() {
                direct.lip = None;
            }
            if paint.is_some() {
                direct.paint = None;
            }
        }
        // without highlights the second hair colour is the main one: no direct colour is needed for it
        if !c.enable_highlights && direct.hair.is_none() && highlight.is_none() {
            direct.highlight = None;
        }
        self.appearance.direct_colors = Some(direct).filter(|d| !d.is_empty());
        self.palette = found;

        // height and chest: the lerp of the tribe's range by the slider (0..100), inverted from the scale / the chest bone pose
        let c = &mut self.appearance.customize;
        if let Some((short, tall)) = cmp.stature_range(c.tribe, c.gender).filter(|(s, t)| t > s) {
            let h = ((self.scale - short) / (tall - short) * 100.0).round();
            if (-1.0..=101.0).contains(&h) {
                c.height = h.clamp(0.0, 100.0) as u8;
            } else {
                self.notes.push(format!("scale {} is outside the stature range {short}..{tall} of the tribe: height left at the default", self.scale));
            }
        }
        if let (Some((small, full)), Some(b)) = (cmp.bust_range(c.tribe), self.bust_scale) {
            let axis = (0..3).max_by(|x, y| (full[*x] - small[*x]).abs().total_cmp(&(full[*y] - small[*y]).abs())).unwrap_or(0);
            let span = full[axis] - small[axis];
            if span.abs() > 1e-4 {
                let t = ((b[axis] - small[axis]) / span * 100.0).round();
                if (-1.0..=101.0).contains(&t) {
                    c.bust = t.clamp(0.0, 100.0) as u8;
                } else {
                    self.notes.push("the chest bone scale is outside the tribe's range: bust left at the default".into());
                }
            }
        }

        // weapon variants: the first IMC variant whose material id is the `vNNNN` of the blob
        for (w, bw) in [(self.appearance.main_hand.as_mut(), self.weapons.first()), (self.appearance.off_hand.as_mut(), self.weapons.get(1))] {
            let (Some(w), Some(bw)) = (w, bw) else { continue };
            let path = format!("chara/weapon/w{0:04}/obj/body/b{1:04}/b{1:04}.imc", bw.set, bw.kind);
            match ImcFile::read(src, &path) {
                Ok(imc) => {
                    let hit = (1..=imc.count as usize).find(|v| imc.variant(0, *v).is_some_and(|e| e.material_id as u16 == bw.material));
                    match hit {
                        Some(v) => w.variant = v as u16,
                        None => self.notes.push(format!("weapon w{:04}: no IMC variant uses material v{:04}: variant {} kept", bw.set, bw.material, w.variant)),
                    }
                }
                Err(e) => self.notes.push(format!("weapon w{:04}: {path}: {e}", bw.set)),
            }
        }
        Ok(())
    }
}

/// A minimal blob written here: a Highlander male (body code 301) with a second-clan face, a dyed body piece, an empty head, one
/// weapon, two shapes and a chest pose.
#[cfg(test)]
pub(crate) const BLOB: &str = r#"{
      "CustomizeData": {"LipStick": true, "Highlights": false, "FacePaintReversed": false},
      "CustomizeParameter": {"SkinColor": {"X": 0.5, "Y": 0.4, "Z": 0.3}, "LipColor": {"X": 0.2, "Y": 0.1, "Z": 0.1, "W": 0.25},
        "MainColor": {"X": 0.1, "Y": 0.2, "Z": 0.3}, "MeshColor": {"X": 0.1, "Y": 0.2, "Z": 0.3}, "OptionColor": {"X": 0.4, "Y": 0.4, "Z": 0.4},
        "LeftColor": {"X": 0.7, "Y": 0.5, "Z": 0.2, "W": 0}, "RightColor": {"X": 0.7, "Y": 0.5, "Z": 0.2, "W": 0}, "DecalColor": {"X": 0, "Y": 0, "Z": 0, "W": 0.9}, "MuscleTone": 2},
      "EquipmentModelIds": [{"Id": 0, "Variant": 0}, {"Id": 6196, "Variant": 1, "Stain0": 33, "Stain1": 37}, {"Id": 0, "Variant": 0}, {"Id": 0, "Variant": 0}, {"Id": 0, "Variant": 0},
        {"Id": 170, "Variant": 1}, {"Id": 53, "Variant": 1}, {"Id": 53, "Variant": 1}, {"Id": 164, "Variant": 1}, {"Id": 53, "Variant": 1}],
      "GenderRace": 301,
      "Models": [
        {"Path": {"GamePath": "chara/equipment/e6196/model/c0301e6196_top.mdl"}, "Enabled": true, "Materials": []},
        {"Path": {"GamePath": "chara/human/c0301/obj/hair/h0179/model/c0301h0179_hir.mdl"}, "Enabled": true, "Materials": []},
        {"Path": {"GamePath": "chara/human/c0301/obj/face/f0104/model/c0301f0104_fac.mdl"}, "Enabled": true, "Materials": [],
          "ShapeAttributeGroup": {"EnabledShapeMask": 7, "EnabledAttributeMask": 5, "ShapeMasks": [{"Item1": "shp_brw_c", "Item2": 1}, {"Item1": "shp_eye_b", "Item2": 2}, {"Item1": "shp_nse_a", "Item2": 0}],
            "AttributeMasks": [{"Item1": "atr_fv_a", "Item2": 0}, {"Item1": "atr_fv_b", "Item2": 1}, {"Item1": "atr_fv_c", "Item2": 2}]}}
      ],
      "Skeleton": {"Transform": {"Translation": [0, 0, 0], "Rotation": [0, 0, 0, 1], "Scale": [1.056, 1.056, 1.056]},
        "PartialSkeletons": [{"HandlePath": "x", "HkSkeleton": {"BoneNames": ["n_root", "j_mune_l"], "BoneParents": [-1, 0]},
          "Poses": [{"Pose": [{"Translation": [0, 0, 0], "Rotation": [0, 0, 0, 1], "Scale": [1, 1, 1]}, {"Translation": [0, 0, 0], "Rotation": [0, 0, 0, 1], "Scale": [1.08, 1.2, 1.184]}]}]}]},
      "Attaches": [{"Models": [{"Path": {"GamePath": "chara/weapon/w2701/obj/body/b0036/model/w2701b0036.mdl"}, "Enabled": true,
        "Materials": [{"Path": {"FullPath": "|x|chara/weapon/w2701/obj/body/b0036/material/v0002/mt_w2701b0036_a.mtrl", "GamePath": "mt_w2701b0036_a.mtrl"}}]}]}]
    }"#;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_blob_gives_race_face_hair_pieces_weapon_and_shapes() {
        let l = MeddleLook::parse(BLOB).unwrap();
        let a = &l.appearance;
        let c = &a.customize;
        assert_eq!((c.race, c.gender, c.tribe), (1, 0, 2), "body code 301 is the Highlander male");
        assert_eq!((c.head, c.hair), (4, 179), "face f0104 is face 4 of the second clan");
        assert_eq!((c.eyebrows, c.eyes, c.nose, c.jaw), (3, 2, 1, 0), "the letter of an active shape key is the byte value");
        assert_eq!(c.mouth, 0x80, "the lipstick flag is bit 7 of the mouth byte");
        assert_eq!(c.facial_features, 0b101, "attribute groups a and c are on, b off");
        assert!(!c.enable_highlights);
        let body = a.piece(CharaSlot::Body).unwrap();
        assert_eq!((body.set, body.variant, body.dye, body.dye2), (6196, 1, 33, 37));
        assert!(a.piece(CharaSlot::Head).is_none(), "an empty id stays empty");
        assert_eq!(a.piece(CharaSlot::RightRing).unwrap().set, 164, "the ring order is right then left");
        assert_eq!(a.piece(CharaSlot::LeftRing).unwrap().set, 53);
        let w = a.main_hand.as_ref().unwrap();
        assert_eq!((w.set, w.kind, w.variant), (2701, 36, 2), "the weapon variant starts as its material id");
        assert!(a.off_hand.is_none());
        assert_eq!(l.scale, 1.056);
        assert_eq!(l.bust_scale, Some([1.08, 1.2, 1.184]));
        assert_eq!(l.muscle_tone, Some(2.0));
        assert!(l.unknown.iter().any(|u| u.contains("face paint")));
        // the colours are direct until the palette is read
        let d = a.direct_colors.unwrap();
        assert_eq!(d.skin, Some([0.5, 0.4, 0.3]));
        assert_eq!(d.lip, Some([0.2, 0.1, 0.1, 0.25]));
        assert_eq!(d.paint.map(|p| p[3]), Some(0.9));
        // the equipment ids name accessories the blob did not load as models
        assert!(l.notes.iter().any(|n| n.contains("set 53") && n.contains("no model")), "{:?}", l.notes);
    }

    #[test]
    fn a_blob_without_a_body_code_is_an_error() {
        assert!(MeddleLook::parse("{}").is_err());
        assert!(MeddleLook::parse(r#"{"GenderRace": 9901}"#).is_err());
        assert!(MeddleLook::parse("not json").is_err());
    }

    #[test]
    fn body_codes_follow_the_models_order() {
        assert_eq!(body_code(1), Some((1, 1, 0)));
        assert_eq!(body_code(2), Some((1, 1, 1)));
        assert_eq!(body_code(3), Some((1, 2, 0)));
        assert_eq!(body_code(8), Some((4, 7, 1)));
        assert_eq!(body_code(12), Some((3, 5, 1)));
        assert_eq!(body_code(14), Some((6, 11, 1)));
        assert_eq!(body_code(16), Some((7, 13, 1)));
        assert_eq!(body_code(18), Some((8, 15, 1)));
        assert_eq!(body_code(19), None);
    }

    #[test]
    fn the_direct_colours_survive_the_appearance_file() {
        let l = MeddleLook::parse(BLOB).unwrap();
        let text = l.appearance.to_text();
        let (b, w) = Appearance::parse_with_warnings(&text).unwrap();
        assert!(w.is_empty(), "{w:?}");
        assert_eq!(b.direct_colors.unwrap().eye_left, l.appearance.direct_colors.unwrap().eye_left);
        let plain = Appearance::default().to_text();
        assert!(!plain.contains("direct_colors"), "an appearance without direct colours writes the text it always wrote");
    }
}
