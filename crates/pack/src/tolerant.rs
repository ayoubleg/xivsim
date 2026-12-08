//! Reading a pack file the way a newer or older author wrote it (PACK_GUIDE section 0, point 12: both directions).
//!
//! The schemas of `schema.rs` deny unknown keys so that a typo is found; this module keeps that check but turns it into
//! a warning: a key (or a table) the engine does not know is dropped from the document, with a P014, and the rest is
//! read as usual. An entry of a list whose `type` / `kind` value the engine does not know (an unknown enum variant) is
//! dropped with a P015. Any other schema error stays an error (P011).

use serde::de::DeserializeOwned;
use serde_path_to_error::Segment;

use crate::diag::{toml_error, Diagnostic};

/// Upper bound of the keys dropped from one file (a runaway loop guard, never reached by a real file).
const MAX_DROPS: usize = 256;

/// Parses `text` as a `T`. Unknown keys and unknown variants are dropped with a warning (P014 / P015); every other
/// error is a P011 error (position from the parser) and gives `None`.
pub fn parse<T: DeserializeOwned>(file: &str, text: &str, diags: &mut Vec<Diagnostic>) -> Option<T> {
    let first = match toml::from_str::<T>(text) {
        Ok(v) => return Some(v),
        Err(e) => e,
    };
    let Ok(mut doc) = toml::from_str::<toml::Value>(text) else {
        diags.push(toml_error("P011", file, text, &first));
        return None;
    };
    let mut notes = Vec::new();
    for _ in 0..MAX_DROPS {
        match serde_path_to_error::deserialize::<_, T>(doc.clone()) {
            Ok(v) => {
                diags.extend(notes);
                return Some(v);
            }
            Err(e) => {
                let msg = e.inner().to_string();
                let segs: Vec<Segment> = e.path().iter().cloned().collect();
                match drop_node(&mut doc, &segs, &msg) {
                    Some(note) => notes.push(note.locate(file, text)),
                    None => {
                        // a real error (the keys dropped so far are not reported: the file is refused)
                        let near = name_between_ticks(&msg)
                            .map(str::to_string)
                            .or_else(|| segs.iter().rev().find_map(|s| if let Segment::Map { key } = s { Some(key.clone()) } else { None }));
                        let d = Diagnostic::error("P011", file, msg.trim().to_string());
                        diags.push(match near {
                            Some(n) => d.near(text, &n),
                            None => d.at(1, 1),
                        });
                        return None;
                    }
                }
            }
        }
    }
    diags.push(toml_error("P011", file, text, &first));
    None
}

/// What was dropped, before it is placed in the source.
struct Dropped {
    code: &'static str,
    /// word looked for in the source to place the warning
    near: String,
    message: String,
}

impl Dropped {
    fn locate(self, file: &str, text: &str) -> Diagnostic {
        Diagnostic::warn(self.code, file, self.message).near(text, &self.near)
    }
}

fn name_between_ticks(msg: &str) -> Option<&str> {
    msg.split('`').nth(1)
}

fn walk<'a>(v: &'a mut toml::Value, segs: &[Segment]) -> Option<&'a mut toml::Value> {
    let mut cur = v;
    for s in segs {
        cur = match (s, cur) {
            (Segment::Map { key }, toml::Value::Table(t)) => t.get_mut(key)?,
            (Segment::Seq { index }, toml::Value::Array(a)) => a.get_mut(*index)?,
            _ => return None,
        };
    }
    Some(cur)
}

fn path_text(segs: &[Segment]) -> String {
    let mut out = String::new();
    for s in segs {
        match s {
            Segment::Map { key } => {
                if !out.is_empty() {
                    out.push('.');
                }
                out.push_str(key);
            }
            Segment::Seq { index } => out.push_str(&format!("[{index}]")),
            _ => {}
        }
    }
    if out.is_empty() { "(top level)".to_string() } else { out }
}

/// Removes from `doc` what the error `msg` (raised at `segs`) refuses, when it is an unknown key or an unknown variant.
fn drop_node(doc: &mut toml::Value, segs: &[Segment], msg: &str) -> Option<Dropped> {
    if msg.starts_with("unknown field") {
        let name = name_between_ticks(msg)?.to_string();
        // the error is raised in the table that holds the key; some serde versions put the key itself last in the path
        for upto in [segs.len(), segs.len().saturating_sub(1)] {
            let parent = &segs[..upto];
            if let Some(toml::Value::Table(t)) = walk(doc, parent) {
                if t.remove(&name).is_some() {
                    return Some(Dropped {
                        code: "P014",
                        message: format!("unknown key {name:?} in {} ignored (written for a newer sim?)", path_text(parent)),
                        near: name,
                    });
                }
            }
        }
        return None;
    }
    if msg.starts_with("unknown variant") {
        // drop the entry (the nearest element of a list) the value belongs to
        let at = segs.iter().rposition(|s| matches!(s, Segment::Seq { .. }))?;
        let (list, Segment::Seq { index }) = (&segs[..at], &segs[at]) else { return None };
        if let Some(toml::Value::Array(a)) = walk(doc, list) {
            if *index < a.len() {
                a.remove(*index);
                let word = name_between_ticks(msg).unwrap_or("").to_string();
                return Some(Dropped {
                    code: "P015",
                    message: format!("entry {index} of {}: unknown value {word:?}, the entry is ignored (written for a newer sim?)",
                        path_text(list)),
                    near: word,
                });
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde::Deserialize;

    #[derive(Debug, Deserialize, PartialEq)]
    #[serde(deny_unknown_fields)]
    struct Inner {
        a: u32,
    }

    #[derive(Debug, Deserialize, PartialEq)]
    #[serde(rename_all = "snake_case")]
    enum Kind {
        Known,
    }

    #[derive(Debug, Deserialize, PartialEq)]
    #[serde(deny_unknown_fields)]
    struct Item {
        kind: Kind,
    }

    #[derive(Debug, Deserialize, PartialEq)]
    #[serde(deny_unknown_fields)]
    struct Doc {
        n: u32,
        #[serde(default)]
        inner: Vec<Inner>,
        #[serde(default)]
        item: Vec<Item>,
    }

    #[test]
    fn clean_file_has_no_warning() {
        let mut d = Vec::new();
        let v: Doc = parse("t:f.toml", "n = 1\n[[inner]]\na = 2\n", &mut d).unwrap();
        assert_eq!(v.inner, vec![Inner { a: 2 }]);
        assert!(d.is_empty());
    }

    #[test]
    fn unknown_keys_and_tables_are_dropped_with_a_warning() {
        let mut d = Vec::new();
        let src = "n = 1\nfuture = 3\n[[inner]]\na = 2\nnewer = true\n[future_table]\nx = 1\n";
        let v: Doc = parse("t:f.toml", src, &mut d).unwrap();
        assert_eq!(v, Doc { n: 1, inner: vec![Inner { a: 2 }], item: vec![] });
        assert_eq!(d.len(), 3, "{d:?}");
        assert!(d.iter().all(|x| x.code == "P014" && !x.is_error() && x.line > 0));
    }

    #[test]
    fn unknown_variant_drops_the_entry() {
        let mut d = Vec::new();
        let src = "n = 1\n[[item]]\nkind = \"known\"\n[[item]]\nkind = \"from_the_future\"\n";
        let v: Doc = parse("t:f.toml", src, &mut d).unwrap();
        assert_eq!(v.item.len(), 1);
        assert_eq!(d.len(), 1);
        assert_eq!(d[0].code, "P015");
    }

    #[test]
    fn other_errors_stay_errors() {
        let mut d = Vec::new();
        assert!(parse::<Doc>("t:f.toml", "n = \"text\"\nfuture = 1\n", &mut d).is_none());
        assert!(d.iter().any(|x| x.code == "P011" && x.is_error()));
        let mut d = Vec::new();
        assert!(parse::<Doc>("t:f.toml", "n = = 1", &mut d).is_none());
    }
}
