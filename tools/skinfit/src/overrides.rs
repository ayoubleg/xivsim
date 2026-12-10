//! `--overrides corrections.json`: the knobs an iterating AI (or a patient human) turns after reading `report.json`.
//!
//! ```json
//! {
//!   "map": { "<source bone>": "<game bone>", "<other source bone>": null },
//!   "facing_deg": 180,
//!   "scale": 1.05,
//!   "offset": [0, 0.02, 0],
//!   "length_scale": { "j_ude_a_l": 1.1 },
//!   "thickness_scale": { "j_asi_a_l": 0.9 },
//!   "bone_offset": { "j_kao": [0, 0.01, 0] },
//!   "exclude_meshes": ["Mesh name"],
//!   "name": "OutputName"
//! }
//! ```
//! `map`: force a source bone onto a game bone (any bone of the reference skeleton, also skirt or ear bones); `null`
//! removes the automatic match, the bone then follows its nearest matched ancestor. Every key is optional.

use serde_json::{json, Value};
use std::collections::BTreeMap;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Overrides {
    pub map: BTreeMap<String, Option<String>>,
    pub facing_deg: Option<f64>,
    pub scale: Option<f64>,
    pub offset: Option<[f64; 3]>,
    pub length_scale: BTreeMap<String, f64>,
    pub thickness_scale: BTreeMap<String, f64>,
    pub bone_offset: BTreeMap<String, [f64; 3]>,
    pub exclude_meshes: Vec<String>,
    pub name: Option<String>,
    /// `false` (default): the mesh keeps its own size and proportions, the race's skeleton adapts to it (see `fit.rs`).
    /// `true`: the old behaviour, the mesh is scaled and deformed to the race's proportions.
    pub fit_to_race: bool,
}

fn v3(v: &Value, what: &str) -> Result<[f64; 3], String> {
    let a = v.as_array().filter(|a| a.len() == 3).ok_or_else(|| format!("{what}: expected [x, y, z]"))?;
    let f = |i: usize| a[i].as_f64().ok_or_else(|| format!("{what}: not a number"));
    Ok([f(0)?, f(1)?, f(2)?])
}

fn nums(v: Option<&Value>, what: &str) -> Result<BTreeMap<String, f64>, String> {
    let mut m = BTreeMap::new();
    if let Some(o) = v {
        for (k, x) in o.as_object().ok_or_else(|| format!("{what}: expected an object"))? {
            m.insert(k.clone(), x.as_f64().ok_or_else(|| format!("{what}.{k}: not a number"))?);
        }
    }
    Ok(m)
}

impl Overrides {
    pub fn parse(text: &str) -> Result<Overrides, String> {
        let v: Value = serde_json::from_str(text.trim_start_matches('\u{feff}')).map_err(|e| format!("corrections: {e}"))?;
        let o = v.as_object().ok_or("corrections: expected a JSON object")?;
        const KNOWN: [&str; 10] = ["map", "facing_deg", "scale", "offset", "length_scale", "thickness_scale", "bone_offset", "exclude_meshes", "name", "fit_to_race"];
        if let Some(k) = o.keys().find(|k| !KNOWN.contains(&k.as_str()) && !k.starts_with('_')) {
            return Err(format!("corrections: unknown key {k:?} (known: {})", KNOWN.join(", ")));
        }
        let mut r = Overrides::default();
        if let Some(m) = o.get("map") {
            for (k, x) in m.as_object().ok_or("map: expected an object")? {
                r.map.insert(k.clone(), match x {
                    Value::Null => None,
                    Value::String(s) => Some(s.clone()),
                    _ => return Err(format!("map.{k}: expected a bone name or null")),
                });
            }
        }
        r.facing_deg = o.get("facing_deg").map(|x| x.as_f64().ok_or("facing_deg: not a number")).transpose()?;
        r.scale = o.get("scale").map(|x| x.as_f64().filter(|s| *s > 0.0).ok_or("scale: expected a positive number")).transpose()?;
        r.offset = o.get("offset").map(|x| v3(x, "offset")).transpose()?;
        r.length_scale = nums(o.get("length_scale"), "length_scale")?;
        r.thickness_scale = nums(o.get("thickness_scale"), "thickness_scale")?;
        if let Some(b) = o.get("bone_offset") {
            for (k, x) in b.as_object().ok_or("bone_offset: expected an object")? {
                r.bone_offset.insert(k.clone(), v3(x, &format!("bone_offset.{k}"))?);
            }
        }
        if let Some(a) = o.get("exclude_meshes") {
            r.exclude_meshes = a.as_array().ok_or("exclude_meshes: expected a list")?.iter().filter_map(|x| x.as_str().map(str::to_string)).collect();
        }
        r.name = o.get("name").and_then(Value::as_str).map(str::to_string);
        r.fit_to_race = o.get("fit_to_race").map(|x| x.as_bool().ok_or("fit_to_race: expected true or false")).transpose()?.unwrap_or(false);
        Ok(r)
    }

    pub fn to_json(&self) -> Value {
        let mut o = serde_json::Map::new();
        if !self.map.is_empty() {
            o.insert("map".into(), Value::Object(self.map.iter().map(|(k, v)| (k.clone(), v.clone().map_or(Value::Null, Value::String))).collect()));
        }
        if let Some(x) = self.facing_deg {
            o.insert("facing_deg".into(), json!(x));
        }
        if let Some(x) = self.scale {
            o.insert("scale".into(), json!(x));
        }
        if let Some(x) = self.offset {
            o.insert("offset".into(), json!(x));
        }
        if !self.length_scale.is_empty() {
            o.insert("length_scale".into(), json!(self.length_scale));
        }
        if !self.thickness_scale.is_empty() {
            o.insert("thickness_scale".into(), json!(self.thickness_scale));
        }
        if !self.bone_offset.is_empty() {
            o.insert("bone_offset".into(), json!(self.bone_offset));
        }
        if !self.exclude_meshes.is_empty() {
            o.insert("exclude_meshes".into(), json!(self.exclude_meshes));
        }
        if let Some(n) = &self.name {
            o.insert("name".into(), json!(n));
        }
        if self.fit_to_race {
            o.insert("fit_to_race".into(), json!(true));
        }
        Value::Object(o)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip() {
        let text = r#"{"map":{"Hair1":"j_kami_a","Skirt":null},"facing_deg":180,"scale":1.1,"offset":[0,0.5,0],
            "length_scale":{"j_ude_a_l":1.2},"bone_offset":{"j_kao":[0,0.01,0]},"exclude_meshes":["Eyelash"],"name":"X","_comment":"free"}"#;
        let o = Overrides::parse(text).unwrap();
        assert_eq!(o.map["Hair1"].as_deref(), Some("j_kami_a"));
        assert_eq!(o.map["Skirt"], None);
        assert_eq!(o.facing_deg, Some(180.0));
        let again = Overrides::parse(&o.to_json().to_string()).unwrap();
        assert_eq!(o, again);
    }

    #[test]
    fn rejects_mistakes() {
        assert!(Overrides::parse(r#"{"scal":1}"#).unwrap_err().contains("unknown key"));
        assert!(Overrides::parse(r#"{"scale":-1}"#).is_err());
        assert!(Overrides::parse(r#"{"offset":[1,2]}"#).is_err());
        assert!(Overrides::parse("[]").is_err());
    }
}
