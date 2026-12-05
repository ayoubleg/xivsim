//! `xvfx`: the Apricot VFX runtime (the game's effect engine), renderer-agnostic.
//!
//! Input: a parsed `.avfx` ([`xivsim_xivformats::avfx::AvfxFile`]). Output, every frame: draw lists
//! ([`draw::DrawList`]) that a renderer turns into GPU work. No Bevy, no wgpu, no file system: builds for
//! `wasm32-unknown-unknown`.
//!
//! Behaviour reference: the strict path of the Godot sim (Waju-Sims, `waju-sim/scenes/tea/visuals/xiv_vfx/`), itself a
//! transcription of the game's units (project notes). Every function names the GDScript / C++ function
//! and the unit it ports. Godot workarounds (node trees, sub-viewports, sRGB round trips, YALM scaling, the x mirror of
//! the instance root) are NOT ported: matrices here are in the engine's own space (yalm, left-handed), see
//! [`math`] for the convention.
//!
//! Layout:
//! - [`rng`]: the global xorshift stream (ONE per runtime; the order of draws is behaviour).
//! - [`curve`]: key / RGB / 1-axis / 3-axis / colour curve evaluation with random records.
//! - [`math`]: Basis / Xform (float32, Godot operator order), rotation orders, ComposeSRT by CCOT.
//! - [`def`]: an AVFX prepared for the runtime (curves decoded once).
//! - [`emitter`]: emitter clock, matrix chain (PICd modes), spawn driver D1, shape generators D2, child preamble D3.
//! - [`particle`]: particle instance base (ctor rolls, curves, clock, life, loops) and the hook for particle types.
//! - [`instance`]: one playing effect (scheduler, timeline items, clips, binders, root matrix, end of life).
//! - [`runtime`]: the world that owns the RNG and the instances and steps them in the Godot tree order.
//! - [`draw`]: the draw-list data model and the render state read from the AVFX flags.
//! - [`kinds`]: the particle types (Model, LightModel, Quad, Decal, DecalRing, Disc, Laser, Windmill, Powder, Line):
//!   ctor draws, per-frame evaluation, geometry; billboards and the [`kinds::Camera`] of [`Runtime::draw_list_cam`].

pub mod curve;
pub mod def;
pub mod draw;
pub mod emitter;
pub mod instance;
pub mod kinds;
pub mod math;
pub mod particle;
pub mod rng;
pub mod runtime;

/// AVFX frames per second: ages, lives and key times are in 30 fps frames (`xiv_curve.gd:18`, `AVFX_FPS` of xivformats).
pub const FPS: f64 = 30.0;

pub use runtime::Runtime;
