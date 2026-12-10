//! Bone-name tables: source naming conventions (MMD Japanese and English, VRM humanoid, Mixamo, Unreal, VRoid) -> a
//! neutral humanoid slot id (`l_upper_arm`, `hips`, `r_index2`...) -> the game's bone name (`j_ude_a_l`, `j_kosi`...).

use crate::model::SrcBone;

pub const FINGERS: [&str; 5] = ["thumb", "index", "middle", "ring", "little"];
const SIDED: [&str; 8] = ["shoulder", "upper_arm", "lower_arm", "hand", "upper_leg", "lower_leg", "foot", "toe"];
pub const CENTER: [&str; 6] = ["hips", "spine", "chest", "upper_chest", "neck", "head"];

/// Every slot id, centre first.
pub fn all_slots() -> Vec<String> {
    let mut v: Vec<String> = CENTER.iter().map(|s| s.to_string()).collect();
    for side in ["l", "r"] {
        for s in SIDED {
            v.push(format!("{side}_{s}"));
        }
        for f in FINGERS {
            for n in 1..=3 {
                v.push(format!("{side}_{f}{n}"));
            }
        }
    }
    v
}

/// The game bone a slot drives (the same names for every race), if the game skeleton has an equivalent.
pub fn target_name(slot: &str) -> Option<String> {
    let (side, base) = match slot.split_once('_') {
        Some((s @ ("l" | "r"), b)) => (Some(s), b),
        _ => (None, slot),
    };
    let sfx = side.map(|s| format!("_{s}")).unwrap_or_default();
    let n = match base {
        "hips" => "j_kosi".to_string(),
        "spine" => "j_sebo_a".to_string(),
        "chest" => "j_sebo_b".to_string(),
        "upper_chest" => "j_sebo_c".to_string(),
        "neck" => "j_kubi".to_string(),
        "head" => "j_kao".to_string(),
        "shoulder" => format!("j_sako{sfx}"),
        "upper_arm" => format!("j_ude_a{sfx}"),
        "lower_arm" => format!("j_ude_b{sfx}"),
        "hand" => format!("j_te{sfx}"),
        "upper_leg" => format!("j_asi_a{sfx}"),
        "lower_leg" => format!("j_asi_b{sfx}"),
        "foot" => format!("j_asi_d{sfx}"),
        "toe" => format!("j_asi_e{sfx}"),
        f => {
            let (word, num) = f.split_at(f.len() - 1);
            let g = match word {
                "thumb" => "oya",
                "index" => "hito",
                "middle" => "naka",
                "ring" => "kusu",
                "little" => "ko",
                _ => return None,
            };
            let l = match num {
                "1" => "a",
                "2" => "b",
                _ => return None,
            };
            format!("j_{g}_{l}{sfx}")
        }
    };
    Some(n)
}

/// Slots in the order the fitter aims a bone at (first available, with a distinct position, wins).
pub fn aim_of(slot: &str) -> Vec<String> {
    let (side, base) = match slot.split_once('_') {
        Some((s @ ("l" | "r"), b)) => (format!("{s}_"), b.to_string()),
        _ => (String::new(), slot.to_string()),
    };
    let s = |b: &str| format!("{side}{b}");
    let c = |b: &str| b.to_string();
    match base.as_str() {
        "hips" => vec![c("chest"), c("upper_chest"), c("neck")],
        "spine" => vec![c("chest"), c("upper_chest"), c("neck")],
        "chest" => vec![c("upper_chest"), c("neck")],
        "upper_chest" => vec![c("neck")],
        "neck" => vec![c("head")],
        "shoulder" => vec![s("upper_arm")],
        "upper_arm" => vec![s("lower_arm")],
        "lower_arm" => vec![s("hand")],
        "hand" => vec![s("middle1"), s("index1"), s("ring1")],
        "upper_leg" => vec![s("lower_leg")],
        "lower_leg" => vec![s("foot")],
        "foot" => vec![s("toe")],
        f if f.len() > 1 && FINGERS.iter().any(|w| f.starts_with(w)) => {
            let (word, n) = f.split_at(f.len() - 1);
            match n {
                "1" => vec![s(&format!("{word}2"))],
                "2" => vec![s(&format!("{word}3"))],
                _ => vec![],
            }
        }
        _ => vec![],
    }
}

/// The slot whose direction a bone follows when it has no aim of its own (head, toe...).
pub fn parent_slot(slot: &str) -> Option<String> {
    let (side, base) = match slot.split_once('_') {
        Some((s @ ("l" | "r"), b)) => (format!("{s}_"), b.to_string()),
        _ => (String::new(), slot.to_string()),
    };
    let p = match base.as_str() {
        "head" => "neck",
        "neck" => "upper_chest",
        "toe" => "foot",
        "hand" => "lower_arm",
        "foot" => "lower_leg",
        f if f.len() > 1 && FINGERS.iter().any(|w| f.starts_with(w)) => {
            let (word, n) = f.split_at(f.len() - 1);
            match n {
                "2" => return Some(format!("{side}{word}1")),
                "3" => return Some(format!("{side}{word}2")),
                _ => "hand",
            }
        }
        _ => return None,
    };
    Some(format!("{side}{p}"))
}

fn ascii_fold(c: char) -> char {
    match c {
        '０'..='９' => (b'0' + (c as u32 - '０' as u32) as u8) as char,
        'Ａ'..='Ｚ' => (b'A' + (c as u32 - 'Ａ' as u32) as u8) as char,
        'ａ'..='ｚ' => (b'a' + (c as u32 - 'ａ' as u32) as u8) as char,
        _ => c,
    }
}

/// Lower-case tokens of a bone name (camelCase, separators, digits, ASCII / CJK boundaries split).
fn tokens(name: &str) -> Vec<String> {
    let folded: String = name.chars().map(ascii_fold).collect::<String>().replace('左', " left ").replace('右', " right ");
    let mut out: Vec<String> = Vec::new();
    let mut cur = String::new();
    let mut prev: Option<char> = None;
    for c in folded.chars() {
        if !c.is_alphanumeric() {
            if !cur.is_empty() {
                out.push(std::mem::take(&mut cur));
            }
            prev = None;
            continue;
        }
        if let Some(p) = prev {
            let split = (p.is_lowercase() && c.is_uppercase()) || (p.is_ascii_alphabetic() != c.is_ascii_alphabetic()) || (p.is_ascii_digit() != c.is_ascii_digit());
            if split && !cur.is_empty() {
                out.push(std::mem::take(&mut cur));
            }
        }
        cur.push(c);
        prev = Some(c);
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out.into_iter().map(|t| t.to_lowercase()).collect()
}

const NOISE: [&str; 8] = ["j", "bip", "bip001", "bip01", "mixamorig", "def", "c", "armature"];

/// `(side, core)`: side `l` / `r` when the name carries one, core = the other tokens joined.
pub fn normalize(name: &str) -> (Option<char>, String) {
    let mut side = None;
    let mut core = String::new();
    for t in tokens(name) {
        match t.as_str() {
            "l" | "left" => side = side.or(Some('l')),
            "r" | "right" => side = side.or(Some('r')),
            n if NOISE.contains(&n) => {}
            _ => core.push_str(&t),
        }
    }
    (side, core)
}

fn base_alias(core: &str, has_upleg: bool) -> Option<&'static str> {
    Some(match core {
        "hips" | "hip" | "pelvis" | "lowerbody" | "下半身" => "hips",
        "spine" | "spine01" | "upperbody" | "上半身" | "torso" => "spine",
        "chest" | "spine1" | "spine02" | "upperbody2" | "上半身2" => "chest",
        "upperchest" | "spine2" | "spine03" | "upperbody3" | "上半身3" => "upper_chest",
        "neck" | "neck01" | "首" => "neck",
        "head" | "頭" => "head",
        "shoulder" | "clavicle" | "collar" | "肩" => "shoulder",
        "upperarm" | "arm" | "uparm" | "腕" => "upper_arm",
        "lowerarm" | "forearm" | "elbow" | "ひじ" | "肘" => "lower_arm",
        "hand" | "wrist" | "手首" => "hand",
        "upperleg" | "upleg" | "thigh" | "足" | "legupper" => "upper_leg",
        "leg" => {
            if has_upleg {
                "lower_leg"
            } else {
                "upper_leg"
            }
        }
        "lowerleg" | "calf" | "knee" | "shin" | "ひざ" | "膝" => "lower_leg",
        "foot" | "ankle" | "足首" => "foot",
        "toes" | "toe" | "toebase" | "ball" | "toetip" | "つま先" | "足先ex" => "toe",
        _ => return None,
    })
}

const FINGER_WORDS: [(&str, &str); 17] = [
    ("indexfinger", "index"),
    ("middlefinger", "middle"),
    ("ringfinger", "ring"),
    ("littlefinger", "little"),
    ("thumb", "thumb"),
    ("index", "index"),
    ("middle", "middle"),
    ("ring", "ring"),
    ("little", "little"),
    ("pinky", "little"),
    ("pinkie", "little"),
    ("親指", "thumb"),
    ("人指", "index"),
    ("人差指", "index"),
    ("中指", "middle"),
    ("薬指", "ring"),
    ("小指", "little"),
];

/// `(finger, joint number 0..3)` of a finger core name (`handindex2`, `親指1`, `thumbproximal`...).
fn finger(core: &str) -> Option<(&'static str, u8)> {
    let c = core.strip_prefix("hand").unwrap_or(core);
    for (w, f) in FINGER_WORDS {
        if let Some(rest) = c.strip_prefix(w) {
            let n = match rest {
                "metacarpal" => 0,
                "proximal" => 1,
                "intermediate" => 2,
                "distal" => 3,
                d if !d.is_empty() && d.bytes().all(|b| b.is_ascii_digit()) => d.parse::<u8>().ok()?,
                _ => return None,
            };
            return Some((f, n));
        }
    }
    None
}

/// Slot of a bone name, with a score (0.95 plain alias, 0.8 MMD "D" deform copy).
pub fn classify(name: &str, has_upleg: bool) -> Option<(String, f64)> {
    let (side, core) = normalize(name);
    let try_core = |c: &str, score: f64| -> Option<(String, f64)> {
        if let Some((f, n)) = finger(c) {
            let sd = side?;
            return (1..=3).contains(&n).then(|| (format!("{sd}_{f}{n}"), score));
        }
        let b = base_alias(c, has_upleg)?;
        if SIDED.contains(&b) {
            Some((format!("{}_{b}", side?), score))
        } else if side.is_none() {
            Some((b.to_string(), score))
        } else {
            None
        }
    };
    if let Some(r) = try_core(&core, 0.95) {
        return Some(r);
    }
    if !core.is_ascii() {
        if let Some(stem) = core.strip_suffix('d') {
            return try_core(stem, 0.8);
        }
    }
    None
}

/// One source bone recognised as a slot.
#[derive(Clone, Debug)]
pub struct Cand {
    pub src: usize,
    pub slot: String,
    pub score: f64,
    pub how: &'static str,
}

/// All recognised bones; several bones may share a slot (the caller picks the primary with `primaries`).
pub fn match_bones(bones: &[SrcBone]) -> Vec<Cand> {
    let has_upleg = bones.iter().any(|b| {
        let (_, c) = normalize(&b.name);
        c == "upleg" || c == "upperleg"
    });
    let mut out = Vec::new();
    for (i, b) in bones.iter().enumerate() {
        if let Some(h) = &b.humanoid {
            out.push(Cand { src: i, slot: h.clone(), score: 1.0, how: "humanoid" });
            continue;
        }
        let hit = classify(&b.name, has_upleg).map(|r| (r, "name")).or_else(|| b.alt.as_deref().and_then(|a| classify(a, has_upleg)).map(|r| (r, "name")));
        if let Some(((slot, score), how)) = hit {
            out.push(Cand { src: i, slot, score, how });
        }
    }
    out
}

/// Best candidate of each slot: highest score, then the lowest bone index.
pub fn primaries(c: &[Cand]) -> std::collections::BTreeMap<String, Cand> {
    let mut m: std::collections::BTreeMap<String, Cand> = Default::default();
    for x in c {
        match m.get(&x.slot) {
            Some(o) if o.score >= x.score => {}
            _ => {
                m.insert(x.slot.clone(), x.clone());
            }
        }
    }
    m
}

/// Map a VRM humanoid bone name (`leftUpperArm`, `rightIndexProximal`...) to a slot id.
pub fn vrm_slot(vrm: &str) -> Option<String> {
    let (side, rest) = if let Some(r) = vrm.strip_prefix("left") {
        (Some("l"), r)
    } else if let Some(r) = vrm.strip_prefix("right") {
        (Some("r"), r)
    } else {
        (None, vrm)
    };
    let (_, core) = normalize(rest);
    let slot = match (side, core.as_str()) {
        (None, "hips" | "spine" | "chest" | "neck" | "head") => core.clone(),
        (None, "upperchest") => "upper_chest".into(),
        (Some(s), "shoulder") => format!("{s}_shoulder"),
        (Some(s), "upperarm") => format!("{s}_upper_arm"),
        (Some(s), "lowerarm") => format!("{s}_lower_arm"),
        (Some(s), "hand") => format!("{s}_hand"),
        (Some(s), "upperleg") => format!("{s}_upper_leg"),
        (Some(s), "lowerleg") => format!("{s}_lower_leg"),
        (Some(s), "foot") => format!("{s}_foot"),
        (Some(s), "toes") => format!("{s}_toe"),
        (Some(s), c) => {
            let (f, n) = finger(c)?;
            if !(1..=3).contains(&n) {
                return None;
            }
            format!("{s}_{f}{n}")
        }
        _ => return None,
    };
    Some(slot)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn slot(n: &str) -> Option<String> {
        classify(n, false).map(|x| x.0)
    }

    #[test]
    fn mmd_japanese() {
        assert_eq!(slot("左腕").as_deref(), Some("l_upper_arm"));
        assert_eq!(slot("右ひじ").as_deref(), Some("r_lower_arm"));
        assert_eq!(slot("左手首").as_deref(), Some("l_hand"));
        assert_eq!(slot("上半身2").as_deref(), Some("chest"));
        assert_eq!(slot("下半身").as_deref(), Some("hips"));
        assert_eq!(slot("左足首").as_deref(), Some("l_foot"));
        assert_eq!(slot("右足").as_deref(), Some("r_upper_leg"));
        assert_eq!(slot("左人指２").as_deref(), Some("l_index2"));
        assert_eq!(slot("左親指０"), None);
        assert_eq!(slot("左足D").as_deref(), Some("l_upper_leg"));
        assert_eq!(classify("左足D", false).unwrap().1, 0.8);
        assert_eq!(slot("左足先EX").as_deref(), Some("l_toe"));
        assert_eq!(slot("センター"), None);
    }

    #[test]
    fn mmd_english_mixamo_vroid_unreal() {
        assert_eq!(slot("Shoulder_L").as_deref(), Some("l_shoulder"));
        assert_eq!(slot("IndexFinger1_R").as_deref(), Some("r_index1"));
        assert_eq!(slot("mixamorig:LeftHandThumb2").as_deref(), Some("l_thumb2"));
        assert_eq!(slot("mixamorig:RightUpLeg").as_deref(), Some("r_upper_leg"));
        assert_eq!(slot("mixamorig:Spine1").as_deref(), Some("chest"));
        assert_eq!(slot("J_Bip_L_UpperArm").as_deref(), Some("l_upper_arm"));
        assert_eq!(slot("J_Bip_C_UpperChest").as_deref(), Some("upper_chest"));
        assert_eq!(slot("upperarm_l").as_deref(), Some("l_upper_arm"));
        assert_eq!(slot("calf_r").as_deref(), Some("r_lower_leg"));
        assert_eq!(slot("pinky_02_l").as_deref(), Some("l_little2"));
        assert_eq!(slot("spine_03").as_deref(), Some("upper_chest"));
        assert_eq!(slot("Head_end"), None);
    }

    #[test]
    fn leg_is_lower_only_with_upleg() {
        assert_eq!(classify("mixamorig:LeftLeg", true).unwrap().0, "l_lower_leg");
        assert_eq!(classify("Leg_L", false).unwrap().0, "l_upper_leg");
    }

    #[test]
    fn game_names() {
        assert_eq!(target_name("l_upper_arm").as_deref(), Some("j_ude_a_l"));
        assert_eq!(target_name("r_middle2").as_deref(), Some("j_naka_b_r"));
        assert_eq!(target_name("l_index3"), None);
        assert_eq!(target_name("hips").as_deref(), Some("j_kosi"));
        assert_eq!(vrm_slot("rightIndexProximal").as_deref(), Some("r_index1"));
        assert_eq!(vrm_slot("upperChest").as_deref(), Some("upper_chest"));
        assert_eq!(vrm_slot("leftToes").as_deref(), Some("l_toe"));
    }
}
