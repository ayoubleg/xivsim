//! A layout's ObSetReferencedList gates individual placements, including lights
//! inside shared groups. Keep both sets resident so a seek or a weather packet
//! can change rooms without loading assets or resetting group timelines.

use std::collections::BTreeMap;

use xivsim_xivformats::layer::{asset_type, Layer};
use xivsim_xivformats::obsb::ObsbFile;

use super::cpu::{GameFiles, Node};
use super::lights::EngineLight;

#[derive(Clone, Debug)]
struct Track {
    file: Option<ObsbFile>,
    nominal: bool,
    active: bool,
    nodes: Vec<usize>,
    lights: Vec<usize>,
}

#[derive(Clone, Debug)]
struct GroupLight {
    index: usize,
    parent: usize,
    id: u32,
    enabled: bool,
    visible: bool,
}

#[derive(Clone, Debug, Default)]
pub struct Switches {
    tracks: Vec<Track>,
    by_path: BTreeMap<(String, bool), usize>,
    full_lights: Option<Vec<EngineLight>>,
    group_lights: Vec<GroupLight>,
    lights_dirty: bool,
    incomplete: bool,
    hidden: Vec<bool>,
    last: Option<(Option<u32>, f32)>,
}

impl Switches {
    /// Only resolve direct LGB references. Object IDs inside different SGBs
    /// can overlap. Their children inherit the enclosing group's visibility.
    pub(super) async fn layer(
        &mut self,
        files: &dyn GameFiles,
        layer: &Layer,
        nominal: bool,
        warnings: &mut Vec<String>,
    ) -> BTreeMap<(u32, u32), usize> {
        let mut refs = BTreeMap::new();
        for r in &layer.ob_set_referenced {
            if !matches!(r.asset_type, asset_type::BG | asset_type::LAY_LIGHT | asset_type::SHARED_GROUP) {
                continue;
            }
            let path = r.ob_set_asset_path.to_ascii_lowercase().replace('\\', "/");
            if !path.ends_with(".obsb") {
                continue;
            }
            let key = (path.clone(), nominal);
            let id = if let Some(&id) = self.by_path.get(&key) {
                id
            } else {
                let file = files.read(&path).await.and_then(|b| ObsbFile::parse(&b).map_err(|e| e.to_string()));
                if let Err(e) = &file {
                    warnings.push(format!("{path}: {e}, using the nominal room"));
                }
                let id = self.tracks.len();
                self.tracks.push(Track { file: file.ok(), nominal, active: nominal, nodes: vec![], lights: vec![] });
                self.by_path.insert(key, id);
                id
            };
            refs.insert((r.asset_type, r.instance_id), id);
        }
        // An unreferenced placement in the main room can be a persistent
        // prop (including an event-controlled group). An alternate must
        // never appear unconditionally, even with an incomplete export.
        if !nominal {
            let missing = self.tracks.len();
            for o in &layer.instances {
                if matches!(o.asset_type, asset_type::BG | asset_type::LAY_LIGHT | asset_type::SHARED_GROUP) {
                    refs.entry((o.asset_type, o.instance_id)).or_insert(missing);
                }
            }
            if refs.values().any(|&i| i == missing) {
                warnings.push(format!("{}: missing alternate object track, using the nominal room", layer.name));
                self.tracks.push(Track { file: None, nominal, active: nominal, nodes: vec![], lights: vec![] });
            }
        }
        refs
    }

    pub(super) fn incomplete(&mut self) {
        self.incomplete = true;
    }

    pub(super) fn check_models(&mut self, nodes: &[Node], drawable: impl Fn(&str) -> bool) -> bool {
        let missing = self.tracks.iter().filter(|t| !t.nominal).flat_map(|t| &t.nodes)
            .filter_map(|&i| nodes[i].model.as_deref()).any(|path| !drawable(path));
        self.incomplete |= missing;
        !missing
    }

    pub(super) fn node(&mut self, track: usize, node: usize) {
        self.tracks[track].nodes.push(node);
    }

    pub(super) fn light(&mut self, track: usize, light: usize) {
        self.tracks[track].lights.push(light);
    }

    pub(super) fn group_light(&mut self, parent: usize, index: usize, id: u32, enabled: bool) {
        self.group_lights.push(GroupLight { index, parent, id, enabled, visible: true });
    }

    pub fn hidden(&self, node: usize) -> bool {
        self.hidden.get(node).copied().unwrap_or(false)
    }

    /// A missing track or a weather sent ahead of the next room must never leave two floors
    /// (or none). Fall back to the nominal layer list as a unit.
    pub(super) fn apply(&mut self, weather: Option<u32>, time: f32, nodes: usize) {
        if self.tracks.is_empty() || self.last == Some((weather, time)) {
            return;
        }
        self.last = Some((weather, time));
        let active = weather.filter(|_| !self.incomplete).and_then(|id| {
            self.tracks.iter().map(|t| t.file.as_ref()?.enabled_at(id, time)).collect::<Option<Vec<_>>>()
        }).filter(|on| self.tracks.iter().all(|t| t.nodes.is_empty())
            || self.tracks.iter().zip(on).any(|(t, &yes)| yes && !t.nodes.is_empty()));
        self.hidden.resize(nodes, false);
        for (i, track) in self.tracks.iter_mut().enumerate() {
            track.active = active.as_ref().map_or(track.nominal, |v| v[i]);
            for &n in &track.nodes {
                self.hidden[n] = !track.active;
            }
        }
        self.lights_dirty = true;
    }

    /// Group visibility is resolved by the animation system in the same frame.
    /// The GPU list is independent of Bevy's inherited entity visibility.
    pub(super) fn lights(
        &mut self,
        nodes: &[Node],
        hidden: &[bool],
        objects: &BTreeMap<(usize, u32), bool>,
        lights: &mut Vec<EngineLight>,
    ) -> bool {
        for g in &mut self.group_lights {
            let mut here = Some(g.parent);
            let mut on = objects.get(&(g.parent, g.id)).copied().unwrap_or(g.enabled);
            while let Some(i) = here {
                if hidden.get(i).copied().unwrap_or(false) {
                    on = false;
                    break;
                }
                here = nodes[i].parent;
            }
            self.lights_dirty |= g.visible != on;
            g.visible = on;
        }
        if !std::mem::take(&mut self.lights_dirty) { return false; }
        let source = self.full_lights.get_or_insert_with(|| lights.clone());
        let mut keep = vec![true; source.len()];
        for track in &self.tracks {
            for &n in &track.lights {
                keep[n] = track.active;
            }
        }
        for g in &self.group_lights { keep[g.index] &= g.visible; }
        let selected: Vec<_> = source.iter().zip(keep).filter_map(|(l, on)| on.then(|| l.clone())).collect();
        if selected == *lights {
            return false;
        }
        *lights = selected;
        true
    }
}
