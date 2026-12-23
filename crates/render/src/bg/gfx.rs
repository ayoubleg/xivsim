//! Fine graphics switches of the level (docs/tech/perf-decor.md, docs/tech/ui.md "Réglages vidéo"): what the player may turn
//! off to save time. The app writes [`DecorGfx`] from its video settings; every field is read by the pass it names, and the
//! default (everything on) is the behaviour before the switches existed. None of them touches what a fight needs to be read
//! (floor, omens, markers): they only drop level atmosphere.

use bevy::prelude::*;

use super::lights::GpuLight;

/// How many of the level's lights the level shader sums.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LightDetail {
    /// every light of the level (the game's lighting)
    #[default]
    All,
    /// the half with the largest range ([`reduce`]): fewer lights per fragment, the small local lights go
    Reduced,
}

/// Which of the fog the level draws.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum FogDetail {
    /// the distance fog of the level shader, the screen fog pass (`bg::screenfog`, reads a copy of the depth) and the
    /// volumetric fog meshes (`vfog`)
    #[default]
    Full,
    /// the distance fog of the level shader only: no depth copy, no screen fog pass, no volumetric fog meshes
    Simple,
    /// no fog at all
    Off,
}

impl FogDetail {
    /// The passes that read the copy of the level's depth run.
    pub fn depth_passes(self) -> bool {
        self == FogDetail::Full
    }
}

/// The level's atmosphere switches. `Default` = all on.
#[derive(Resource, Clone, Copy, Debug, PartialEq, Eq)]
pub struct DecorGfx {
    pub fog: FogDetail,
    /// the sky volume painted behind the level where no depth was written (`sky.wgsl`)
    pub sky: bool,
    /// the cloud layers (`bg::cloud`)
    pub clouds: bool,
    /// the light-shaft meshes (`bg::shaft`)
    pub shafts: bool,
    /// the water surface (`bg::water`): its meshes, the copy of the opaque colour and the depth copy the water reads. The app
    /// also turns it off under `Decor::ArenaOnly` (the water is the room, not the platform)
    pub water: bool,
    pub lights: LightDetail,
    /// the client's glare pass (option `Glare_DX11`, default 2 = on; `post.wgsl` `glare_*`, docs/tech/npc-re/glare-exe.md): the
    /// half-resolution source, the blur pyramid and the composite before the tone map. Off = the game's value 0, nothing runs
    pub glare: bool,
}

impl Default for DecorGfx {
    fn default() -> Self {
        DecorGfx { fog: FogDetail::Full, sky: true, clouds: true, shafts: true, water: true, lights: LightDetail::All, glare: true }
    }
}

/// The lights kept by [`LightDetail::Reduced`]: the larger half by range (the ones that reach the most of the floor), in
/// their original order. Ties at the cut keep the earlier lights. One light or none: unchanged.
pub fn reduce(lights: &[GpuLight]) -> Vec<GpuLight> {
    reduced_indices(lights).into_iter().map(|i| lights[i]).collect()
}

/// Preserve original indices for the model shader's per-light flags.
pub(crate) fn reduced_indices(lights: &[GpuLight]) -> Vec<usize> {
    let keep = lights.len().div_ceil(2);
    let mut order: Vec<usize> = (0..lights.len()).collect();
    order.sort_by(|&a, &b| lights[b].pos_range[3].total_cmp(&lights[a].pos_range[3]).then(a.cmp(&b)));
    order.truncate(keep);
    order.sort_unstable();
    order
}

#[cfg(test)]
mod tests {
    use super::*;

    fn light(range: f32) -> GpuLight {
        GpuLight { pos_range: [0.0, 0.0, 0.0, range], ..Default::default() }
    }

    #[test]
    fn reduced_keeps_the_larger_half_in_order() {
        let l = [light(5.0), light(30.0), light(10.0), light(20.0), light(1.0)];
        let r: Vec<f32> = reduce(&l).iter().map(|g| g.pos_range[3]).collect();
        assert_eq!(r, vec![30.0, 10.0, 20.0]);
        assert_eq!(reduce(&l[..1]).len(), 1);
        assert!(reduce(&[]).is_empty());
    }

    #[test]
    fn default_is_everything_on() {
        let g = DecorGfx::default();
        assert!(g.fog == FogDetail::Full && g.sky && g.clouds && g.shafts && g.water && g.lights == LightDetail::All && g.glare);
    }
}
