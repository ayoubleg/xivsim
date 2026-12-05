//! Effects placed in the level: the `VFX` instances of the current phase's layout layers (pack index
//! `[territory."<id>".phase.<phase>] layers`, the same layers the arena draws) and of the shared groups (`.sgb`) those
//! layers place, recursively (depth 8, the C# exporter's limit, `XivExport/Program.cs:737`).
//!
//! Only instances with `IsAutoPlay` set start by themselves; the others wait for a director / timeline event the sim
//! does not report (counted, logged once; OPEN in docs/design/09-implementation-notes.md), unless the pack's `fx.toml`
//! names the trigger record that starts one (`[[level_start]]`, rules.rs: the arena border of TEA).
//!
//! Frame: an instance's world matrix is in game coordinates; the arena root sits at `to_world(0, 0)` (game minus the
//! arena centre). Engine space mirrors Bevy's z; the host basis is `diag(1,1,-1) R diag(-1,1,1)`, the conversion an
//! actor root gets (`actors::root_frame`: a game facing becomes a proper turn about +Y in engine space, local +Z
//! forward). See docs/tech/vfx-in-fight.md section 2.

use std::collections::BTreeSet;

use xivsim_xivformats::layer::{mat_mul, Instance, InstanceKind, Mat4, IDENTITY};
use xivsim_xivformats::lgb::LgbFile;
use xivsim_xivformats::sgb::{disabled_instances, SgbFile};
use xivsim_xvfx::math::{Basis, Vec3, Xform};

use super::actors::{engine_point, mat_xform};
use super::super::arena::{LevelSwitch, VfxKey};
use super::super::shapes::to_world;

/// Shared groups nest at most this deep (XivExport/Program.cs:737).
const MAX_DEPTH: u32 = 8;

/// A raw file as the level walk sees it.
pub enum Raw {
    Ready(std::sync::Arc<Vec<u8>>),
    Loading,
    Failed,
}

/// One `VFX` instance of the level.
#[derive(Clone, Debug)]
pub struct LevelVfx {
    pub path: String,
    pub host: Xform,
    pub key: VfxKey,
    /// `IsAutoPlay` is set
    pub auto_play: bool,
    /// not listed with enable 0 in the layer's `ObSetEnable` (sgb-anim.md section 8: "enable 0" objects start hidden)
    pub enabled: bool,
    /// asset path of the shared group that holds the instance (empty when the layer places it itself)
    pub group: String,
}

impl LevelVfx {
    /// Running before any timeline touched it.
    pub fn default_on(&self) -> bool {
        self.auto_play && self.enabled
    }
}

/// The level effects of one phase once every file is read.
#[derive(Default, Clone)]
pub struct LevelSet {
    /// every VFX instance (the index is the effect's stable id for the run keys)
    pub all: Vec<LevelVfx>,
    /// (effect path, engine host) of the ones running by default (`IsAutoPlay` set and not `ObSetEnable` 0)
    pub effects: Vec<(String, Xform)>,
    /// VFX instances without IsAutoPlay (not started)
    pub not_auto: usize,
    pub not_auto_paths: Vec<String>,
    /// those instances with their engine host: the pack's `fx.toml [[level_start]]` may start one (rules.rs)
    pub manual: Vec<(String, Xform, VfxKey)>,
    /// files that failed to load or parse (the rest is still shown)
    pub errors: Vec<String>,
}

impl LevelSet {
    /// The effects that run now: the default of each, overridden by what the timelines switched. `(index in
    /// [`LevelSet::all`], effect)`.
    pub fn live<'a>(&'a self, sw: Option<&'a LevelSwitch>) -> impl Iterator<Item = (usize, &'a LevelVfx)> {
        self.all.iter().enumerate().filter(move |(_, e)| sw.and_then(|s| s.on.get(&e.key)).copied().unwrap_or_else(|| e.default_on()))
    }
}

/// Game world matrix -> engine host (see the module comment).
pub fn engine_host(m: &Mat4) -> Xform {
    let x = mat_xform(m);
    let flip = |v: Vec3| Vec3::new(v.x, v.y, -v.z);
    let b = &x.basis;
    // B = Mz R Mx: directions mirrored with the positions, the local X axis flipped so the basis stays proper (the
    // local +Z, an actor's forward, keeps its world direction): exactly root_frame's turn for a pure yaw
    let basis = Basis::from_columns(flip(b.column(0)).scale(-1.0), flip(b.column(1)), flip(b.column(2)));
    let o = x.origin;
    let p = engine_point(to_world(xivsim_sim_core::Vec2::new(f64::from(o.x), f64::from(o.z)), f64::from(o.y)));
    Xform::new(basis, p)
}

/// Collects the effects of `layers` (lgb path, layer name). `raw` reads a file (requesting it when needed). `None`
/// while a file is still loading.
pub fn collect(layers: &[(String, String)], raw: &mut dyn FnMut(&str) -> Raw) -> Option<LevelSet> {
    let mut out = LevelSet::default();
    let mut loading = false;
    for (lgb, name) in layers {
        let bytes = match raw(lgb) {
            Raw::Ready(b) => b,
            Raw::Loading => {
                loading = true;
                continue;
            }
            Raw::Failed => {
                out.errors.push(format!("{lgb}: not readable"));
                continue;
            }
        };
        let file = match LgbFile::parse(&bytes) {
            Ok(f) => f,
            Err(e) => {
                out.errors.push(format!("{lgb}: {e}"));
                continue;
            }
        };
        let Some(layer) = file.layer(name) else {
            out.errors.push(format!("{lgb}: no layer {name:?}"));
            continue;
        };
        walk(&layer.name, &layer.instances, &disabled_instances(layer), &mut Vec::new(), &IDENTITY, 0, "", raw, &mut out, &mut loading);
    }
    out.effects = out.all.iter().filter(|e| e.default_on()).map(|e| (e.path.clone(), e.host)).collect();
    (!loading).then_some(out)
}

#[allow(clippy::too_many_arguments)]
fn walk(layer: &str, instances: &[Instance], disabled: &BTreeSet<u32>, path: &mut Vec<u32>, parent: &Mat4, depth: u32, group: &str, raw: &mut dyn FnMut(&str) -> Raw, out: &mut LevelSet, loading: &mut bool) {
    for inst in instances {
        let m = mat_mul(parent, &inst.transform.matrix());
        match &inst.kind {
            InstanceKind::Vfx(v) if !v.asset_path.is_empty() => {
                let p = v.asset_path.to_ascii_lowercase().replace('\\', "/");
                let host = engine_host(&m);
                let e = LevelVfx { path: p.clone(), host, key: (layer.to_string(), path.clone(), inst.instance_id), auto_play: v.is_auto_play != 0, enabled: !disabled.contains(&inst.instance_id), group: group.to_string() };
                let key = e.key.clone();
                out.all.push(e);
                if v.is_auto_play == 0 {
                    out.not_auto += 1;
                    out.not_auto_paths.push(v.asset_path.clone());
                    out.manual.push((p, host, key));
                }
            }
            InstanceKind::SharedGroup(s) if depth < MAX_DEPTH && !s.asset_path.is_empty() => match raw(&s.asset_path) {
                Raw::Ready(b) => match SgbFile::parse(&b) {
                    Ok(sg) => {
                        path.push(inst.instance_id);
                        for l in sg.layers() {
                            walk(layer, &l.instances, &disabled_instances(l), path, &m, depth + 1, &s.asset_path, raw, out, loading);
                        }
                        path.pop();
                    }
                    Err(e) => out.errors.push(format!("{}: {e}", s.asset_path)),
                },
                Raw::Loading => *loading = true,
                Raw::Failed => out.errors.push(format!("{}: not readable", s.asset_path)),
            },
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use xivsim_sim_core::geom::CENTER;
    use xivsim_xivformats::layer::Transform;

    #[test]
    fn switch_overrides_the_default_of_an_effect() {
        let v = |auto, enabled, id| LevelVfx { path: "a.avfx".into(), host: Xform::default(), key: ("l".into(), vec![1], id), auto_play: auto, enabled, group: String::new() };
        let set = LevelSet { all: vec![v(true, true, 1), v(true, false, 2), v(false, true, 3)], ..Default::default() };
        let ids = |sw: Option<&LevelSwitch>| set.live(sw).map(|(k, _)| k).collect::<Vec<_>>();
        assert_eq!(ids(None), vec![0]);
        let mut sw = LevelSwitch::default();
        sw.on.insert(("l".into(), vec![1], 2), true); // C058 starts the one that began hidden
        sw.on.insert(("l".into(), vec![1], 1), false); // C059 stops the running one
        assert_eq!(ids(Some(&sw)), vec![1]);
    }

    #[test]
    fn game_matrix_to_engine_host() {
        // an instance 10 y south of the centre (game +z), turned 90 degrees about +Y in the game's frame
        let t = Transform { translation: [CENTER.x as f32, 2.0, CENTER.z as f32 + 10.0], rotation: [0.0, std::f32::consts::FRAC_PI_2, 0.0], scale: [1.0, 1.0, 1.0] };
        let h = engine_host(&t.matrix());
        // position: engine z = -(game z - centre z)
        assert!((h.origin.x).abs() < 1e-4 && (h.origin.y - 2.0).abs() < 1e-4 && (h.origin.z + 10.0).abs() < 1e-4);
        // a proper rotation (no mirror left in the basis)
        assert!((h.basis.determinant() - 1.0).abs() < 1e-4);
        // the game's local +Z (turned to game +X) stays +X: x is not mirrored
        let f = h.basis.xform(Vec3::new(0.0, 0.0, 1.0));
        assert!((f.x - 1.0).abs() < 1e-4, "{f:?}");
    }
}
