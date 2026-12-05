//! Placeholder colours of a pack, computed from the game's own files (hand-run: the public pack has no game files).
//!
//! `placeholder-colors <pack dir> [--dump <avfx game path>]` reads `<pack>/game/index.toml` (and the base pack's) and
//! writes `<pack>/placeholders.colors.toml`: one `#rrggbb` per status, tether, head-marker lock-on and event object of
//! the index, with its provenance in a comment. No value is chosen by hand:
//! - status: the icon texture (`icon` of the index entry), border band left out (outer 12 % of each side), the mean RGB of
//!   the opaque pixels weighted by their saturation (grey pixels weigh nothing);
//! - tether, lock-on, event object: the colour keys (`Col/RGB`) of every particle of the `.avfx`, each key normalised to
//!   its brightest channel (an effect's colour curves hold HDR amounts); the colour is the MOST SATURATED key (HSV
//!   saturation, first of equals), not a mean: an average of an effect's keys is washed out towards grey / yellow and a
//!   drawn line or disc must stay legible and distinguishable from the others (user feedback 05/12/2026).
//!
//! When nothing in the file has a hue (all grey), the entry is written as the mean grey and flagged `NO HUE` in its
//! comment and on stderr: it is reported, not corrected.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use xivsim_xivformats::avfx::AvfxFile;
use xivsim_xivformats::tex::TexFile;
use xivsim_xivformats::{DirSource, GameSource};

/// Game files of the pack, then of its base pack.
struct Layers(Vec<DirSource>);

impl GameSource for Layers {
    fn read(&self, game_path: &str) -> xivsim_xivformats::Result<Vec<u8>> {
        let mut last = None;
        for l in &self.0 {
            match l.read(game_path) {
                Ok(b) => return Ok(b),
                Err(e) => last = Some(e),
            }
        }
        Err(last.expect("at least one layer"))
    }
}

/// Weighted sum of colours: weight = saturation (HSV), so grey counts for nothing.
#[derive(Default)]
struct Acc {
    sum: [f64; 3],
    w: f64,
    grey: [f64; 3],
    n: usize,
    /// the most saturated sample (strictly greater replaces: the first of equals stays)
    peak: Option<(f64, [f64; 3])>,
}

impl Acc {
    fn add(&mut self, rgb: [f64; 3]) {
        let (mx, mn) = (rgb[0].max(rgb[1]).max(rgb[2]), rgb[0].min(rgb[1]).min(rgb[2]));
        if mx <= 0.0 {
            return;
        }
        let s = (mx - mn) / mx;
        if self.peak.is_none_or(|(ps, _)| s > ps) {
            self.peak = Some((s, rgb));
        }
        for i in 0..3 {
            self.sum[i] += rgb[i] * s;
            self.grey[i] += rgb[i];
        }
        self.w += s;
        self.n += 1;
    }
    /// The most saturated sample, as is (effects: a drawn line / disc must not be washed out by averaging with the pale keys
    /// of an effect's colour curve). (colour, has a hue); no hue when even the peak is below 0.05 saturation.
    fn peak_result(&self) -> Option<([u8; 3], bool)> {
        let (s, rgb) = self.peak?;
        let c: Vec<u8> = rgb.iter().map(|v| (v.clamp(0.0, 1.0) * 255.0).round() as u8).collect();
        Some(([c[0], c[1], c[2]], s >= 0.05))
    }
    /// (colour, has a hue). A hue needs a weight that is not noise (0.05 of a fully saturated sample at least).
    fn result(&self) -> Option<([u8; 3], bool)> {
        if self.n == 0 {
            return None;
        }
        let hue = self.w >= 0.05;
        let c: Vec<u8> = (0..3)
            .map(|i| {
                let v = if hue { self.sum[i] / self.w } else { self.grey[i] / self.n as f64 };
                (v.clamp(0.0, 1.0) * 255.0).round() as u8
            })
            .collect();
        Some(([c[0], c[1], c[2]], hue))
    }
}

fn hex(c: [u8; 3]) -> String {
    format!("#{:02x}{:02x}{:02x}", c[0], c[1], c[2])
}

fn icon_color(src: &Layers, path: &str) -> Result<([u8; 3], bool, usize), String> {
    let tex = TexFile::load(src, path).map_err(|e| format!("{path}: {e}"))?;
    let (w, h) = (tex.width() as usize, tex.height() as usize);
    let px = tex.decode_rgba8(0).map_err(|e| format!("{path}: {e}"))?;
    let (bx, by) = ((w as f64 * 0.12) as usize, (h as f64 * 0.12) as usize);
    let mut acc = Acc::default();
    for y in by..h.saturating_sub(by) {
        for x in bx..w.saturating_sub(bx) {
            let p = &px[(y * w + x) * 4..(y * w + x) * 4 + 4];
            if p[3] < 128 {
                continue;
            }
            acc.add([p[0] as f64 / 255.0, p[1] as f64 / 255.0, p[2] as f64 / 255.0]);
        }
    }
    let (c, hue) = acc.result().ok_or_else(|| format!("{path}: no opaque pixel"))?;
    Ok((c, hue, acc.n))
}

fn avfx_colors(src: &Layers, path: &str) -> Result<Acc, String> {
    let f = AvfxFile::load(src, path).map_err(|e| format!("{path}: {e}"))?;
    let mut acc = Acc::default();
    for p in &f.particles {
        let curves = [p.color.as_ref(), p.disc_edge_in.as_ref(), p.disc_edge_out.as_ref(), p.fres_color_b.as_ref(), p.fres_color_e.as_ref()];
        for c in curves.into_iter().flatten() {
            if let Some(rgb) = &c.rgb {
                for k in &rgb.keys {
                    let m = k.data.iter().cloned().fold(0.0f32, f32::max) as f64;
                    if m > 0.0 {
                        acc.add([k.data[0] as f64 / m, k.data[1] as f64 / m, k.data[2] as f64 / m]);
                    }
                }
            }
        }
    }
    Ok(acc)
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let Some(pack) = args.first().map(PathBuf::from) else {
        eprintln!("usage: placeholder-colors <pack dir> [--dump <avfx path>]");
        std::process::exit(2);
    };
    let packs = pack.parent().unwrap_or(Path::new(".")).to_path_buf();
    let pack_toml: toml::Value = std::fs::read_to_string(pack.join("pack.toml")).expect("pack.toml").parse().expect("pack.toml parses");
    let base = pack_toml.get("pack").and_then(|p| p.get("base")).and_then(|b| b.as_str()).map(str::to_string);
    let mut dirs = vec![pack.join("game")];
    let mut indexes = vec![pack.join("game/index.toml")];
    if let Some(b) = &base {
        dirs.push(packs.join(b).join("game"));
        indexes.push(packs.join(b).join("game/index.toml"));
    }
    let src = Layers(dirs.into_iter().map(DirSource::new).collect());
    if let Some(i) = args.iter().position(|a| a == "--dump") {
        let acc = avfx_colors(&src, &args[i + 1]).expect("dump");
        println!("keys {} weight {:.3} result {:?}", acc.n, acc.w, acc.result().map(|(c, h)| (hex(c), h)));
        return;
    }
    // index entries: the pack's own, then the base's (the pack wins)
    let mut tables: BTreeMap<&str, BTreeMap<String, toml::Value>> = BTreeMap::new();
    for ix in indexes.iter().rev() {
        let Ok(text) = std::fs::read_to_string(ix) else { continue };
        let v: toml::Value = text.parse().unwrap_or_else(|e| panic!("{}: {e}", ix.display()));
        for t in ["status", "tether", "lockon", "npc"] {
            if let Some(tab) = v.get(t).and_then(|x| x.as_table()) {
                for (k, e) in tab {
                    tables.entry(t).or_default().insert(k.clone(), e.clone());
                }
            }
        }
    }
    let mut out = String::new();
    out.push_str("# Placeholder colours of the pack, computed by tools/placeholder-colors from the game's own files (icons of the\n");
    out.push_str("# statuses, colour keys of the effects). Values only, no file content; regenerate with the tool, do not edit by hand.\n");
    out.push_str("# Read by the engine when the game's effect / icon is missing (schema: PlaceholdersToml, crates/pack/src/schema.rs).\n");
    let mut flagged: Vec<String> = Vec::new();
    let line = |out: &mut String, sect: &str, id: &str, note: &str, res: Result<([u8; 3], bool, usize), String>, flagged: &mut Vec<String>| match res {
        Ok((c, hue, n)) => {
            let tag = if hue { String::new() } else { " NO HUE".to_string() };
            if !hue {
                flagged.push(format!("{sect}.{id} {note}"));
            }
            let _ = writeln!(out, "\"{id}\" = \"{}\"   # {note}: {n} samples{tag}", hex(c));
        }
        Err(e) => {
            flagged.push(format!("{sect}.{id} {note}: {e}"));
            let _ = writeln!(out, "# {id} {note}: {e}");
        }
    };
    for (sect, key) in [("status", "status"), ("tether", "tether"), ("lockon", "lockon"), ("eobj", "npc")] {
        let _ = writeln!(out, "\n[{sect}]");
        let mut ids: Vec<(&String, &toml::Value)> = tables.get(key).map(|m| m.iter().collect()).unwrap_or_default();
        ids.sort_by_key(|(k, _)| k.parse::<u64>().unwrap_or(0));
        for (id, e) in ids {
            let names = e.get("names").and_then(|n| n.as_array()).map(|a| a.iter().filter_map(|s| s.as_str()).collect::<Vec<_>>().join("/")).unwrap_or_default();
            match key {
                "status" => {
                    let Some(icon) = e.get("icon").and_then(|i| i.as_str()) else { continue };
                    let note = format!("{names} icon {}", icon.rsplit('/').next().unwrap_or(icon));
                    let res = icon_color(&src, icon);
                    line(&mut out, sect, id, &note, res, &mut flagged);
                }
                "npc" => {
                    // event objects of the index with an effect (the puddle of the Liquid Rage...)
                    if e.get("kind").and_then(|k| k.as_str()) != Some("eobj") {
                        continue;
                    }
                    let Some(path) = e.get("vfx").and_then(|v| v.as_array()).and_then(|a| a.first()).and_then(|p| p.as_str()) else { continue };
                    let note = format!("{names} {}", path.rsplit('/').next().unwrap_or(path));
                    let res = avfx_colors(&src, path).and_then(|a| a.peak_result().map(|(c, h)| (c, h, a.n)).ok_or_else(|| format!("{path}: no colour key")));
                    line(&mut out, sect, id, &note, res, &mut flagged);
                }
                _ => {
                    let Some(path) = e.get("avfx").and_then(|p| p.as_str()) else { continue };
                    let note = format!("{names} {}", path.rsplit('/').next().unwrap_or(path));
                    let res = avfx_colors(&src, path).and_then(|a| a.peak_result().map(|(c, h)| (c, h, a.n)).ok_or_else(|| format!("{path}: no colour key")));
                    line(&mut out, sect, id, &note, res, &mut flagged);
                }
            }
        }
    }
    let target = pack.join("placeholders.colors.toml");
    std::fs::write(&target, out).expect("write");
    eprintln!("written {}", target.display());
    for f in &flagged {
        eprintln!("FLAG {f}");
    }
}
