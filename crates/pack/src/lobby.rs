//! lobby.toml: the scene a pack asks for as the backdrop of the home screen (docs/tech/pack-format.md "lobby.toml").
//!
//! Read like every other pack file (PACK_GUIDE section 0, point 12): a key or a table this sim does not know is dropped
//! with a P014 warning, every other error stays an error.

use serde::Deserialize;

use crate::diag::Diagnostic;
use crate::tolerant;

/// `lobby.toml` of a pack.
#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct SceneFile {
    pub scene: SceneSpec,
    pub camera: CameraSpec,
}

/// Which fight, which instant, what to leave out.
#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct SceneSpec {
    /// phase id (`p3`) or game phase number
    pub phase: String,
    /// the mechanic to run (or `start`; neither = the phase from its first start point)
    #[serde(default)]
    pub mechanic: Option<String>,
    #[serde(default)]
    pub start: Option<String>,
    /// default: the pack's default strat
    #[serde(default)]
    pub strat: Option<String>,
    #[serde(default)]
    pub seed: u64,
    /// the instant to hold, in seconds of the phase's clock (the `t` of a timeline entry)
    pub at: f64,
    /// Play once from this phase time to `at` and then hold the frame. Without it
    /// the scene goes directly to `at` and its display clock keeps running.
    #[serde(default)]
    pub play_from: Option<f64>,
    /// Play the scene's own audio bank, subject to the normal volume settings.
    #[serde(default)]
    pub audio: bool,
    /// screen effects to leave out: `weather` (the colour filter of the weather change goes: the weather before it is
    /// shown), `time_stop` (the freeze of the level and of the effects that a time stop of the rules asks for)
    #[serde(default)]
    pub cut: Vec<String>,
}

/// Camera pose, in the pack's world (the units of the rules: x, height, z) like the camera tool's `[camera]` block.
#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct CameraSpec {
    pub pos: [f32; 3],
    pub look_at: [f32; 3],
    /// vertical field of view
    pub fov_deg: f32,
}

/// Reads the text of a lobby.toml. Unknown keys / tables give P014 warnings in `diags`; any other error is a P011 error
/// there and gives `None`.
pub fn parse(file: &str, text: &str, diags: &mut Vec<Diagnostic>) -> Option<SceneFile> {
    tolerant::parse::<SceneFile>(file, text, diags)
}
