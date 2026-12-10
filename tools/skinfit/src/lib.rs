//! skinfit: fit a 3D character (glTF, GLB, VRM, PMX) onto the skeleton of a game race.
//! See `tools/skinfit/README.md` and `docs/tech/skinfit.md`.

pub mod demo;
pub mod export;
pub mod fit;
pub mod gltf_in;
pub mod jobs;
pub mod math;
pub mod model;
pub mod names;
pub mod overrides;
pub mod pmx;
pub mod refskel;
pub mod render;
pub mod weapon;

use serde_json::{json, Value};
use std::path::{Path, PathBuf};

pub struct Options {
    /// the character; `None` with a weapon = weapon-only skin (the race's skeleton and the weapon)
    pub input: Option<PathBuf>,
    pub race: String,
    pub skeleton: PathBuf,
    pub out: PathBuf,
    pub name: Option<String>,
    pub overrides: Option<PathBuf>,
    pub no_render: bool,
    /// class abbreviation (`BRD`, `MCH`...): animation set, weapon attach type, seat; see `jobs.rs`
    pub job: Option<String>,
    pub weapon: Option<weapon::WeaponOpts>,
    /// manual class description for a class that is not in `jobs.rs`: weapon model set id and animation folder (`bt_2bw_emp`)
    pub weapon_set: Option<u32>,
    pub anim_folder: Option<String>,
    /// scale and deform the mesh to the race's proportions (off by default: the model keeps its size and proportions)
    pub fit_to_race: bool,
    /// write `"SharingAllowed": true` in the blob (docs/tech/skin-share.md 11.5); false (default) keeps the skin local
    pub allow_sharing: bool,
}

pub struct Summary {
    pub report: serde_json::Value,
    pub files: Vec<String>,
}

pub fn load_model(path: &Path) -> Result<model::SrcModel, String> {
    match path.extension().and_then(|e| e.to_str()).map(str::to_lowercase).as_deref() {
        Some("pmx") => pmx::load(path),
        Some("glb" | "gltf" | "vrm") => gltf_in::load(path),
        Some("fbx") => Err("FBX is not read: convert it to glTF / GLB first (any DCC tool or converter does)".into()),
        Some("pmd") => Err("PMD (the old MMD format) is not read: convert it to PMX first".into()),
        other => Err(format!("unsupported input format {other:?}: use .glb, .gltf, .vrm or .pmx")),
    }
}

pub fn run(o: &Options) -> Result<Summary, String> {
    let race_ok = o.race.len() == 5 && o.race.starts_with('c') && o.race[1..].bytes().all(|b| b.is_ascii_digit());
    if !race_ok {
        return Err(format!("--race {:?}: expected a race code like c0801", o.race));
    }
    let mut ov = match &o.overrides {
        Some(p) => overrides::Overrides::parse(&std::fs::read_to_string(p).map_err(|e| format!("{}: {e}", p.display()))?)?,
        None => overrides::Overrides::default(),
    };
    ov.fit_to_race |= o.fit_to_race;
    if o.input.is_none() && o.weapon.is_none() {
        return Err("nothing to convert: give --input (a character) and / or --weapon (an object held by the skin)".into());
    }
    let job = o.job.as_deref().map(jobs::find).transpose()?;
    let rf = refskel::RefSkel::load(&o.skeleton)?;
    let mut model = match &o.input {
        Some(p) => load_model(p)?,
        None => model::SrcModel { name: o.weapon.as_ref().and_then(|w| w.path.file_stem()).map(|s| s.to_string_lossy().into_owned()).unwrap_or_default(), kind: "weapon only".into(), ..Default::default() },
    };
    let name = export::sanitize(&ov.name.clone().or_else(|| o.name.clone()).unwrap_or_else(|| model.name.clone()));
    let fitted = match &o.input {
        Some(_) => Some(fit::fit(&model, &rf, &ov)?),
        None => None,
    };
    // class and weapon: the weapon model set decides the attach state of the race's attach table, the animation folder the clips
    let set = o.weapon_set.or_else(|| o.weapon.as_ref().and_then(|w| w.set)).or_else(|| job.map(|j| j.set));
    let folder = o.anim_folder.clone().or_else(|| job.map(|j| j.folder.to_string()));
    let wpart = match &o.weapon {
        Some(w) => {
            let set = set.ok_or("--weapon needs the class (--job) or a weapon model set (--weapon-set): they decide where the hand holds it")?;
            let wm = load_model(&w.path)?;
            Some(weapon::prepare(&mut model, wm, w, set, job.map_or(1.25, |j| j.weapon_len), job.map_or(0.4, |j| j.grip))?)
        }
        None => None,
    };
    let no_meshes: Vec<fit::FitMesh> = Vec::new();
    let char_meshes = fitted.as_ref().map_or(&no_meshes, |f| &f.meshes);
    let written = export::build(&name, &rf, char_meshes, &model, wpart.as_ref(), fitted.as_ref().and_then(|f| f.skeleton.as_ref()))?;
    let paps = folder.as_deref().map(jobs::paps_of).unwrap_or_default();
    let in_pack = job.is_some_and(|j| j.in_pack && o.anim_folder.is_none());
    let mut index_extra = String::new();
    let mut notes = String::new();
    if let Some(j) = job {
        index_extra += &format!("job = \"{}\"\n", j.abbr);
        notes += &format!("# class {}: fits the party seat \"{}\" (party.toml: [role.{}] job = \"{}\" player = \"<id>\")\n", j.abbr, j.seat, j.seat, j.abbr);
    }
    if let (Some(s), Some(_)) = (set, &wpart) {
        index_extra += &format!("weapon_sets = [{s}]\n");
    }
    if let Some(f) = &folder {
        index_extra += &format!("anim_folder = \"{f}\"\npap_battle_fallback = [\n{}]\n", paps.iter().map(|p| format!("  \"{p}\",\n")).collect::<String>());
        if !in_pack {
            notes += &format!("# the drawn-weapon clips below are not in the common pack: copy them from the game with `collect raw --out <pack>/game <path>` (tools/skinfit/README.md); without them the skin plays the race's base clips\n");
        }
    }
    let source = json!({
        "tool": "skinfit",
        "input": o.input.as_ref().and_then(|p| p.file_name()).map(|n| n.to_string_lossy().into_owned()),
        "format": model.kind,
        "job": job.map(|j| j.abbr),
        "weapon_set": wpart.as_ref().map(|w| w.set),
        "anim_folder": folder,
        "weapon": wpart.as_ref().map(|w| w.report.clone()),
    });
    std::fs::create_dir_all(&o.out).map_err(|e| format!("{}: {e}", o.out.display()))?;
    let mut files = export::write_folder(&o.out, &name, &o.race, &written, &source, &index_extra, &notes, o.allow_sharing)?;

    let mut renders = Vec::new();
    let mut overlay_report: Option<Value> = None;
    if let (false, Some(fitted)) = (o.no_render, fitted.as_ref()) {
        let dir = o.out.join("review");
        std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        // the skeleton the sim will use: the race's (fit_to_race) or the race's with the model's bone lengths
        let mut rf = rf.clone();
        let skin_rest: Vec<math::M4> = match &fitted.skeleton {
            Some(k) => {
                for (i, b) in rf.bones.iter_mut().enumerate() {
                    b.world = k.world[i];
                    b.t = k.local[i].0;
                }
                k.rest.clone()
            }
            None => vec![math::IDENT; rf.bones.len()],
        };
        let rest: Vec<math::M4> = vec![math::IDENT; rf.bones.len()];
        let rest_pos: Vec<Vec<math::V3>> = fitted.meshes.iter().map(|m| render::skinned(m, &skin_rest)).collect();
        let combine = |pose: &[math::M4]| -> Vec<math::M4> { pose.iter().zip(&skin_rest).map(|(p, r)| math::mul(p, r)).collect() };
        let arms = render::pose_matrices(&rf, render::POSE_ARMS_UP);
        let step = render::pose_matrices(&rf, render::POSE_STEP);
        let (arms_skin, step_skin) = (combine(&arms), combine(&step));
        let arms_pos: Vec<Vec<math::V3>> = fitted.meshes.iter().map(|m| render::skinned(m, &arms_skin)).collect();
        let step_pos: Vec<Vec<math::V3>> = fitted.meshes.iter().map(|m| render::skinned(m, &step_skin)).collect();
        let size = (420, 720);
        if fitted.skeleton.is_some() {
            // proof of the "no change of size or proportions" rule: the source silhouette against the converted skin at rest
            let mut iou = serde_json::Map::new();
            for (f, v, key) in [("overlay_front.png", render::View::Front, "front"), ("overlay_side.png", render::View::Side, "side")] {
                let (i, ha, hb) = render::overlay(&dir.join(f), v, &fitted.meshes, &fitted.source_positions, &rest_pos, &rf, size)?;
                iou.insert(key.into(), json!({"iou": (i * 1000.0).round() / 1000.0, "source_height_m": (ha * 1000.0).round() / 1000.0, "converted_height_m": (hb * 1000.0).round() / 1000.0}));
                renders.push(format!("review/{f}"));
            }
            overlay_report = Some(Value::Object(iou));
        }
        let jobs: [(&str, render::View, &Vec<Vec<math::V3>>, &Vec<math::M4>); 5] = [
            ("front.png", render::View::Front, &rest_pos, &rest),
            ("side.png", render::View::Side, &rest_pos, &rest),
            ("back.png", render::View::Back, &rest_pos, &rest),
            ("pose_arms_front.png", render::View::Front, &arms_pos, &arms),
            ("pose_step_side.png", render::View::Side, &step_pos, &step),
        ];
        for (f, v, pos, joints) in jobs {
            render::render(&dir.join(f), v, &fitted.meshes, pos, &model, &rf, joints, &fitted.matched_ref, size)?;
            renders.push(format!("review/{f}"));
        }
    }
    files.extend(renders.iter().cloned());

    let mut report = fitted.as_ref().map_or_else(|| json!({"warnings": model.warnings}), |f| f.report.clone());
    report["class"] = json!({"job": job.map(|j| j.abbr), "weapon_set": set, "anim_folder": folder, "seat": job.map(|j| j.seat), "clips_in_common_pack": in_pack, "clips": paps});
    report["weapon"] = wpart.as_ref().map_or(Value::Null, |w| w.report.clone());
    if let Some(v) = overlay_report {
        report["silhouette_check"] = v;
    }
    report["race"] = json!(o.race);
    report["game_skeleton"] = json!({"file": o.skeleton.file_name().map(|n| n.to_string_lossy().into_owned()), "bones": rf.bones.len()});
    report["corrections"] = ov.to_json();
    report["output"] = json!({"name": name, "files": files, "renders": renders});
    let text = serde_json::to_string_pretty(&report).map_err(|e| e.to_string())?;
    std::fs::write(o.out.join("report.json"), text).map_err(|e| format!("report.json: {e}"))?;
    files.push("report.json".into());
    Ok(Summary { report, files })
}
