//! Meddle player exports (`packs/common/players/<role>/`): `<Name>.glb` (or `<Name>.gltf` + `<Name>.bin`),
//! `<Name>_blob.json` and `cache/` (textures decoded to PNG at `cache/<game path>.png`, colour table images in
//! `cache/color_tables/`, array texture layers in `cache/array_textures/<path>/<name>.<layer>.png`).
//!
//! What the blob holds, and how the Godot pipeline reads it: `Waju-Sims/tools/players/build_player.py` (materials by
//! `Path.FullPath`, `ColorTableBlob.ColorTable.Rows[]` fields `Diffuse/Specular/Emissive` `{X,Y,Z}`, `GlossStrength`,
//! `SpecularStrength`…, `Stain0/1.RowId`, `CustomizeParameter`, `Skeleton.Transform.Scale`, `Models[].Materials`,
//! `Attaches[].Models`, `ShapeAttributeGroup.EnabledAttributeMask`). The material's shader keys and constants are not in
//! the blob: Meddle writes them in the glTF material `extras` (keys as `"Name": "Value"` text, constants as number
//! arrays, plus `ShaderPackage`, `Material`, `RenderBackfaces`, `IsTransparent`); [`material_params`] reads them.
//!
//! Vectors appear in three spellings in the blob (checked on the 8 exports): objects `{"X":..,"Y":..}` (colours, also
//! `{"UU","UV","VU","VV"}` tile matrices), arrays (`Skeleton.Transform`) and space-separated text (`Poses[].Pose[]`);
//! [`floats`] reads all three. Every typed struct keeps its JSON (`json`) so nothing is lost.

use crate::gltf::Gltf;
use crate::{FormatError, Result};
use serde_json::Value;

const F: &str = "Meddle";

/// Numbers of a JSON value: a number, an array of numbers, an object of numbers (in key order X Y Z W / UU UV VU VV,
/// else the map's key order), or space-separated text. `None` for anything else.
pub fn floats(v: &Value) -> Option<Vec<f32>> {
    match v {
        Value::Number(n) => Some(vec![n.as_f64()? as f32]),
        Value::Array(a) => a.iter().map(|x| x.as_f64().map(|f| f as f32)).collect(),
        Value::String(s) => s.split_whitespace().map(|t| t.parse::<f32>().ok()).collect(),
        Value::Object(o) => {
            for keys in [&["X", "Y", "Z", "W"][..], &["UU", "UV", "VU", "VV"][..]] {
                if o.contains_key(keys[0]) {
                    let got: Option<Vec<f32>> = keys.iter().filter(|k| o.contains_key(**k)).map(|k| o[*k].as_f64().map(|f| f as f32)).collect();
                    if got.as_ref().is_some_and(|g| g.len() == o.len()) {
                        return got;
                    }
                }
            }
            o.values().map(|x| x.as_f64().map(|f| f as f32)).collect()
        }
        _ => None,
    }
}

fn s(v: &Value, k: &str) -> String {
    v.get(k).and_then(Value::as_str).unwrap_or_default().to_string()
}
fn arr<'a>(v: &'a Value, k: &str) -> &'a [Value] {
    v.get(k).and_then(Value::as_array).map(Vec::as_slice).unwrap_or(&[])
}

/// `{FullPath, GamePath}`. `FullPath` may carry a Penumbra prefix `|…|` before the resolved path.
#[derive(Clone, Debug, PartialEq)]
pub struct BlobPath {
    pub full_path: String,
    pub game_path: String,
}

impl BlobPath {
    fn of(v: Option<&Value>) -> Self {
        let v = v.unwrap_or(&Value::Null);
        BlobPath { full_path: s(v, "FullPath"), game_path: s(v, "GamePath") }
    }
    /// `FullPath` without its `|…|` prefix (`build_player.py:187`: `full_path.split("|")[-1]`).
    pub fn resolved(&self) -> &str {
        self.full_path.rsplit('|').next().unwrap_or(&self.full_path)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Stain {
    pub row_id: u32,
    pub name: String,
    pub color: Vec<f32>,
    pub json: Value,
}

fn stain(v: Option<&Value>) -> Option<Stain> {
    let v = v.filter(|v| v.is_object())?;
    Some(Stain {
        row_id: v.get("RowId").and_then(Value::as_u64).unwrap_or(0) as u32,
        name: s(v, "Name"),
        color: v.get("Color").and_then(floats).unwrap_or_default(),
        json: v.clone(),
    })
}

#[derive(Clone, Debug, PartialEq)]
pub struct BlobTexture {
    pub path: BlobPath,
    /// `Resource` (`Format`, `Width`, `Height`, `MipLevels`, `ArraySize`, `Dimension`, `MiscFlags`) as stored.
    pub resource: Value,
}

/// One colour table row: every field as numbers (`Diffuse` -> 3 values, `GlossStrength` -> 1, `TileMatrix` -> 4…).
#[derive(Clone, Debug, PartialEq)]
pub struct ColorRow {
    pub fields: Vec<(String, Vec<f32>)>,
}

impl ColorRow {
    pub fn get(&self, name: &str) -> Option<&[f32]> {
        self.fields.iter().find(|(n, _)| n == name).map(|(_, v)| v.as_slice())
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct BlobMaterial {
    pub path: BlobPath,
    pub shpk: String,
    pub shpk_path: String,
    pub textures: Vec<BlobTexture>,
    /// `ColorTableBlob.ColorTable.Rows` (the live, already dyed table, `build_player.py:155-177`).
    pub color_table: Option<Vec<ColorRow>>,
    pub color_dye_table: Option<Value>,
    pub stain0: Option<Stain>,
    pub stain1: Option<Stain>,
    pub render_material_output: Value,
    pub json: Value,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ShapeAttributeGroup {
    pub enabled_shape_mask: u64,
    pub enabled_attribute_mask: u64,
    /// (name, mask) pairs (`Item1`, `Item2`).
    pub shape_masks: Vec<(String, u64)>,
    pub attribute_masks: Vec<(String, u64)>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct BlobModel {
    pub path: BlobPath,
    pub enabled: bool,
    pub stain0: Option<Stain>,
    pub stain1: Option<Stain>,
    pub shape_attribute_group: Option<ShapeAttributeGroup>,
    pub deformer: Option<Value>,
    pub materials: Vec<BlobMaterial>,
    pub json: Value,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Transform {
    pub translation: Vec<f32>,
    pub rotation: Vec<f32>,
    pub scale: Vec<f32>,
}

fn transform(v: Option<&Value>) -> Option<Transform> {
    let v = v?;
    Some(Transform {
        translation: v.get("Translation").and_then(floats)?,
        rotation: v.get("Rotation").and_then(floats)?,
        scale: v.get("Scale").and_then(floats)?,
    })
}

#[derive(Clone, Debug, PartialEq)]
pub struct PartialSkeleton {
    pub handle_path: String,
    pub connected_bone_index: i64,
    pub bone_count: u64,
    pub bone_names: Vec<String>,
    pub bone_parents: Vec<i64>,
    /// `Poses[].Pose[]`: one list of bone transforms per pose.
    pub poses: Vec<Vec<Transform>>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Skeleton {
    pub transform: Option<Transform>,
    pub partial_skeletons: Vec<PartialSkeleton>,
}

fn skeleton(v: Option<&Value>) -> Option<Skeleton> {
    let v = v.filter(|v| v.is_object())?;
    let partial_skeletons = arr(v, "PartialSkeletons")
        .iter()
        .map(|p| {
            let hk = p.get("HkSkeleton").unwrap_or(&Value::Null);
            PartialSkeleton {
                handle_path: s(p, "HandlePath"),
                connected_bone_index: p.get("ConnectedBoneIndex").and_then(Value::as_i64).unwrap_or(-1),
                bone_count: p.get("BoneCount").and_then(Value::as_u64).unwrap_or(0),
                bone_names: arr(hk, "BoneNames").iter().map(|x| x.as_str().unwrap_or_default().to_string()).collect(),
                bone_parents: arr(hk, "BoneParents").iter().map(|x| x.as_i64().unwrap_or(-1)).collect(),
                poses: arr(p, "Poses").iter().map(|po| arr(po, "Pose").iter().filter_map(|t| transform(Some(t))).collect()).collect(),
            }
        })
        .collect();
    Some(Skeleton { transform: transform(v.get("Transform")), partial_skeletons })
}

/// A character (the blob root, or one of its `Attaches[]`: weapons, mounts…).
#[derive(Clone, Debug, PartialEq)]
pub struct BlobCharacter {
    pub gender_race: Option<i64>,
    /// `CustomizeParameter`: name -> numbers (`SkinColor`, `LipColor`, `MuscleTone`…).
    pub customize_parameter: Vec<(String, Vec<f32>)>,
    pub customize_data: Value,
    pub equipment_model_ids: Value,
    pub models: Vec<BlobModel>,
    pub skeleton: Option<Skeleton>,
    /// `Attach` (how this character hangs on its owner: bone index, offset transform, skeletons).
    pub attach: Value,
    pub attaches: Vec<BlobCharacter>,
    pub json: Value,
}

fn material(m: &Value) -> BlobMaterial {
    let ctb = m.get("ColorTableBlob").filter(|v| v.is_object());
    let rows = ctb.and_then(|c| c.get("ColorTable")).filter(|v| v.is_object()).map(|t| {
        arr(t, "Rows")
            .iter()
            .map(|r| ColorRow {
                fields: r.as_object().map(|o| o.iter().filter_map(|(k, v)| Some((k.clone(), floats(v)?))).collect()).unwrap_or_default(),
            })
            .collect()
    });
    BlobMaterial {
        path: BlobPath::of(m.get("Path")),
        shpk: s(m, "Shpk"),
        shpk_path: s(m, "ShpkPath"),
        textures: arr(m, "Textures").iter().map(|t| BlobTexture { path: BlobPath::of(t.get("Path")), resource: t.get("Resource").cloned().unwrap_or(Value::Null) }).collect(),
        color_table: rows,
        color_dye_table: ctb.and_then(|c| c.get("ColorDyeTable")).filter(|v| !v.is_null()).cloned(),
        stain0: stain(m.get("Stain0")),
        stain1: stain(m.get("Stain1")),
        render_material_output: m.get("RenderMaterialOutput").cloned().unwrap_or(Value::Null),
        json: m.clone(),
    }
}

fn pairs(v: &[Value]) -> Vec<(String, u64)> {
    v.iter().map(|p| (s(p, "Item1"), p.get("Item2").and_then(Value::as_u64).unwrap_or(0))).collect()
}

fn model(m: &Value) -> BlobModel {
    BlobModel {
        path: BlobPath::of(m.get("Path")),
        enabled: m.get("Enabled").and_then(Value::as_bool).unwrap_or(true),
        stain0: stain(m.get("Stain0")),
        stain1: stain(m.get("Stain1")),
        shape_attribute_group: m.get("ShapeAttributeGroup").filter(|v| v.is_object()).map(|g| ShapeAttributeGroup {
            enabled_shape_mask: g.get("EnabledShapeMask").and_then(Value::as_u64).unwrap_or(0),
            enabled_attribute_mask: g.get("EnabledAttributeMask").and_then(Value::as_u64).unwrap_or(0),
            shape_masks: pairs(arr(g, "ShapeMasks")),
            attribute_masks: pairs(arr(g, "AttributeMasks")),
        }),
        deformer: m.get("Deformer").filter(|v| !v.is_null()).cloned(),
        materials: arr(m, "Materials").iter().map(material).collect(),
        json: m.clone(),
    }
}

impl BlobCharacter {
    pub fn from_json(v: &Value) -> Self {
        BlobCharacter {
            gender_race: v.get("GenderRace").and_then(Value::as_i64),
            customize_parameter: v
                .get("CustomizeParameter")
                .and_then(Value::as_object)
                .map(|o| o.iter().filter_map(|(k, x)| Some((k.clone(), floats(x)?))).collect())
                .unwrap_or_default(),
            customize_data: v.get("CustomizeData").cloned().unwrap_or(Value::Null),
            equipment_model_ids: v.get("EquipmentModelIds").cloned().unwrap_or(Value::Null),
            models: arr(v, "Models").iter().map(model).collect(),
            skeleton: skeleton(v.get("Skeleton")),
            attach: v.get("Attach").cloned().unwrap_or(Value::Null),
            attaches: arr(v, "Attaches").iter().map(BlobCharacter::from_json).collect(),
            json: v.clone(),
        }
    }
    /// Every material of this character and of its attaches (`build_player.py:142-144`).
    pub fn all_materials(&self) -> Vec<&BlobMaterial> {
        let mut out: Vec<&BlobMaterial> = self.models.iter().flat_map(|m| &m.materials).collect();
        for a in &self.attaches {
            out.extend(a.all_materials());
        }
        out
    }
    pub fn customize(&self, name: &str) -> Option<&[f32]> {
        self.customize_parameter.iter().find(|(n, _)| n == name).map(|(_, v)| v.as_slice())
    }
}

/// A value of a Meddle glTF material `extras` entry.
#[derive(Clone, Debug, PartialEq)]
pub enum ParamValue {
    Text(String),
    Bool(bool),
    Numbers(Vec<f32>),
    Other(Value),
}

/// The `extras` of a glTF material written by Meddle (in the map's key order).
pub fn material_params(gltf: &Gltf, material: usize) -> Vec<(String, ParamValue)> {
    let Some(o) = gltf.materials().get(material).and_then(|m| m.get("extras")).and_then(Value::as_object) else { return Vec::new() };
    o.iter()
        .map(|(k, v)| {
            let p = match v {
                Value::String(t) => ParamValue::Text(t.clone()),
                Value::Bool(b) => ParamValue::Bool(*b),
                Value::Array(_) | Value::Number(_) => floats(v).map(ParamValue::Numbers).unwrap_or_else(|| ParamValue::Other(v.clone())),
                _ => ParamValue::Other(v.clone()),
            };
            (k.clone(), p)
        })
        .collect()
}

/// A loaded export.
#[derive(Clone, Debug)]
pub struct MeddleExport {
    /// File name stem (`Astromancienne`).
    pub name: String,
    pub character: BlobCharacter,
    pub gltf: Gltf,
}

impl MeddleExport {
    /// Loads `<name>_blob.json` and `<name>.glb` (or `<name>.gltf` and its buffers) through `read` (paths relative to
    /// the export folder).
    pub fn load(name: &str, read: &dyn Fn(&str) -> Result<Vec<u8>>) -> Result<Self> {
        let blob_bytes = read(&format!("{name}_blob.json"))?;
        let blob: Value = serde_json::from_slice(strip_bom(&blob_bytes)).map_err(|e| FormatError::invalid(F, format!("blob: {e}")))?;
        let gltf = match read(&format!("{name}.glb")) {
            Ok(b) => Gltf::from_glb(&b, read)?,
            Err(FormatError::NotFound(_)) => Gltf::from_json(&read(&format!("{name}.gltf"))?, read)?,
            Err(e) => return Err(e),
        };
        Ok(MeddleExport { name: name.to_string(), character: BlobCharacter::from_json(&blob), gltf })
    }

    /// Where Meddle's cache holds the PNG of a texture game path (`build_player.py:48`).
    pub fn texture_cache_path(game_path: &str) -> String {
        format!("cache/{}.png", game_path.trim_start_matches('/'))
    }

    /// Every texture game path the blob references (resolved `FullPath`), sorted, without duplicates.
    pub fn texture_paths(&self) -> Vec<String> {
        let mut v: Vec<String> =
            self.character.all_materials().iter().flat_map(|m| m.textures.iter().map(|t| t.path.resolved().to_string())).collect();
        v.sort();
        v.dedup();
        v
    }
}

fn strip_bom(b: &[u8]) -> &[u8] {
    b.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(b)
}

/// Native helper: loads the export in a folder (the one `*_blob.json` there names it).
#[cfg(not(target_arch = "wasm32"))]
pub fn load_dir(dir: &std::path::Path) -> Result<MeddleExport> {
    let io = |e: std::io::Error| FormatError::Io { path: dir.display().to_string(), message: e.to_string() };
    let mut name = None;
    for e in std::fs::read_dir(dir).map_err(io)? {
        let f = e.map_err(io)?.file_name().to_string_lossy().into_owned();
        if let Some(n) = f.strip_suffix("_blob.json") {
            if name.replace(n.to_string()).is_some() {
                return Err(FormatError::invalid(F, format!("several *_blob.json in {}", dir.display())));
            }
        }
    }
    let name = name.ok_or_else(|| FormatError::NotFound(format!("{}/*_blob.json", dir.display())))?;
    let dir = dir.to_path_buf();
    let read = move |rel: &str| -> Result<Vec<u8>> {
        let p = dir.join(rel);
        std::fs::read(&p).map_err(|e| match e.kind() {
            std::io::ErrorKind::NotFound => FormatError::NotFound(p.display().to_string()),
            _ => FormatError::Io { path: p.display().to_string(), message: e.to_string() },
        })
    };
    MeddleExport::load(&name, &read)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn floats_reads_the_three_spellings() {
        assert_eq!(floats(&json!({"X": 1, "Y": 2.5, "Z": 0})), Some(vec![1.0, 2.5, 0.0]));
        assert_eq!(floats(&json!({"UU": 16, "UV": 0, "VU": 0, "VV": 16})), Some(vec![16.0, 0.0, 0.0, 16.0]));
        assert_eq!(floats(&json!([1, 2])), Some(vec![1.0, 2.0]));
        assert_eq!(floats(&json!("0 1E-2 -3")), Some(vec![0.0, 0.01, -3.0]));
        assert_eq!(floats(&json!("a b")), None);
    }

    #[test]
    fn blob_character_typed_view() {
        let v = json!({
            "GenderRace": 1401,
            "CustomizeParameter": {"SkinColor": {"X": 0.5, "Y": 0.4, "Z": 0.3}, "MuscleTone": 1.0},
            "Models": [{"Path": {"FullPath": "|1_2|chara/x.mdl", "GamePath": "chara/x.mdl"}, "Enabled": true,
                        "ShapeAttributeGroup": {"EnabledShapeMask": 0, "EnabledAttributeMask": 5, "ShapeMasks": [], "AttributeMasks": [{"Item1": "atr_a", "Item2": 1}]},
                        "Materials": [{"Path": {"FullPath": "|1_2|chara/m.mtrl", "GamePath": "m.mtrl"}, "Shpk": "skin.shpk",
                            "Textures": [{"Path": {"FullPath": "chara/t.tex", "GamePath": "chara/t.tex"}, "Resource": {"Width": 4}}],
                            "ColorTableBlob": {"ColorTable": {"Rows": [{"Diffuse": {"X": 1, "Y": 0, "Z": 0}, "GlossStrength": 50}]}, "ColorDyeTable": null}}]}],
            "Skeleton": {"Transform": {"Translation": [1, 2, 3], "Rotation": [0, 0, 0, 1], "Scale": [1, 1, 1]},
                         "PartialSkeletons": [{"HandlePath": "h", "ConnectedBoneIndex": -1, "BoneCount": 1,
                            "HkSkeleton": {"BoneNames": ["n_root"], "BoneParents": [-1]},
                            "Poses": [{"Pose": [{"Translation": "0 1 0", "Rotation": "0 0 0 1", "Scale": "1 1 1"}]}]}]},
            "Attaches": []
        });
        let c = BlobCharacter::from_json(&v);
        assert_eq!(c.gender_race, Some(1401));
        assert_eq!(c.customize("SkinColor"), Some(&[0.5, 0.4, 0.3][..]));
        let m = &c.models[0].materials[0];
        assert_eq!(m.path.resolved(), "chara/m.mtrl");
        assert_eq!(m.color_table.as_ref().unwrap()[0].get("Diffuse"), Some(&[1.0, 0.0, 0.0][..]));
        assert!(m.color_dye_table.is_none());
        assert_eq!(c.models[0].shape_attribute_group.as_ref().unwrap().attribute_masks, vec![("atr_a".to_string(), 1)]);
        let sk = c.skeleton.as_ref().unwrap();
        assert_eq!(sk.partial_skeletons[0].poses[0][0].translation, vec![0.0, 1.0, 0.0]);
        assert_eq!(sk.transform.as_ref().unwrap().translation, vec![1.0, 2.0, 3.0]);
        assert_eq!(MeddleExport::texture_cache_path("chara/t.tex"), "cache/chara/t.tex.png");
    }
}
