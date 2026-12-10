//! Havok animation data as stored in `.sklb` and `.pap` files: the binary tagfile ([`tagfile`]), the
//! `hkaAnimationContainer` with its skeletons and animation bindings, and the spline-compressed animation codec
//! ([`spline`]).
//!
//! Member names and meanings follow the trusted C# port (`Waju-Sims/tools/XivExport/Anim/Havok/HkSkeleton.cs`,
//! `AnimationBinding.cs`): `hkaSkeleton` {`bones[].name`, `parentIndices`, `referencePose` (VEC12: translation xyzw,
//! rotation xyzw, scale xyzw)}, `hkaAnimationBinding` {`transformTrackToBoneIndices` (empty = identity),
//! `blendHint` (0 normal, 1 additive), `animation`}.

pub mod spline;
pub mod tagfile;

use crate::{FormatError, Result};
pub use spline::{RotationQuantization, SplineCompressedAnimation, TrackSample};
pub use tagfile::{ObjId, Tagfile, Value};

const F: &str = "Havok";

/// Local bone transform (`hkQsTransform`): translation, rotation quaternion xyzw, scale.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct QsTransform {
    pub translation: [f32; 3],
    pub rotation: [f32; 4],
    pub scale: [f32; 3],
}

impl QsTransform {
    pub const IDENTITY: QsTransform = QsTransform { translation: [0.0; 3], rotation: [0.0, 0.0, 0.0, 1.0], scale: [1.0; 3] };

    /// From a VEC12 value (the w of translation and scale is dropped).
    pub fn from_vec12(v: &[f32]) -> Result<Self> {
        if v.len() != 12 {
            return Err(FormatError::invalid(F, format!("transform has {} floats, expected 12", v.len())));
        }
        Ok(Self { translation: [v[0], v[1], v[2]], rotation: [v[4], v[5], v[6], v[7]], scale: [v[8], v[9], v[10]] })
    }
}

impl From<TrackSample> for QsTransform {
    fn from(s: TrackSample) -> Self {
        Self { translation: s.translation, rotation: s.rotation, scale: s.scale }
    }
}

/// `hkaSkeleton`: bone names, parent indices (-1 = root) and the reference (rest) pose.
#[derive(Clone, Debug, PartialEq)]
pub struct Skeleton {
    pub name: Option<String>,
    pub bone_names: Vec<String>,
    pub parents: Vec<i32>,
    pub reference_pose: Vec<QsTransform>,
}

impl Skeleton {
    pub fn from_tagfile(t: &Tagfile, obj: ObjId) -> Result<Self> {
        let name = t.string(obj, "name").ok().map(str::to_owned);
        let bone_names = t
            .objects_of(obj, "bones")?
            .into_iter()
            .map(|b| b.ok_or_else(|| FormatError::invalid(F, "null bone")).and_then(|b| t.string(b, "name").map(str::to_owned)))
            .collect::<Result<Vec<_>>>()?;
        let parents = t.ints(obj, "parentIndices")?.into_iter().map(|p| p as i32).collect::<Vec<_>>();
        let reference_pose = t
            .array(obj, "referencePose")?
            .iter()
            .map(|v| match v {
                Value::Vec(f) => QsTransform::from_vec12(f),
                _ => Err(FormatError::invalid(F, "referencePose item is not a vector")),
            })
            .collect::<Result<Vec<_>>>()?;
        if parents.len() != bone_names.len() || reference_pose.len() != bone_names.len() {
            return Err(FormatError::invalid(
                F,
                format!("skeleton arrays differ: {} bones, {} parents, {} poses", bone_names.len(), parents.len(), reference_pose.len()),
            ));
        }
        for (i, &p) in parents.iter().enumerate() {
            if p >= i as i32 {
                return Err(FormatError::invalid(F, format!("bone {} has parent {p} >= its index {i}", bone_names[i])));
            }
        }
        Ok(Self { name, bone_names, parents, reference_pose })
    }

    pub fn bone_index(&self, name: &str) -> Option<usize> {
        self.bone_names.iter().position(|n| n == name)
    }
}

/// The animation object of a binding.
#[derive(Clone, Debug, PartialEq)]
pub enum Animation {
    SplineCompressed(SplineCompressedAnimation),
    /// Any other class (kept by name: no decoder; the C# exporter skips these clips too).
    Other { class: String },
    /// Null reference.
    None,
}

impl Animation {
    pub fn class_name(&self) -> &str {
        match self {
            Animation::SplineCompressed(_) => "hkaSplineCompressedAnimation",
            Animation::Other { class } => class,
            Animation::None => "",
        }
    }
    /// Duration in seconds (0 when the animation is not decoded).
    pub fn duration(&self) -> f32 {
        match self {
            Animation::SplineCompressed(a) => a.duration,
            _ => 0.0,
        }
    }
}

/// `hkaAnimationBinding`.
#[derive(Clone, Debug, PartialEq)]
pub struct AnimationBinding {
    pub original_skeleton_name: Option<String>,
    /// Track i drives bone `track_to_bone[i]`; empty = identity.
    pub track_to_bone: Vec<i32>,
    /// `blendHint` 1.
    pub additive: bool,
    pub animation: Animation,
}

impl AnimationBinding {
    pub fn from_tagfile(t: &Tagfile, obj: ObjId) -> Result<Self> {
        let track_to_bone = t.ints(obj, "transformTrackToBoneIndices")?.into_iter().map(|v| v as i32).collect();
        let additive = match t.int(obj, "blendHint")? {
            0 => false,
            1 => true,
            h => return Err(FormatError::invalid(F, format!("blendHint {h}"))),
        };
        let animation = match t.object(obj, "animation")? {
            None => Animation::None,
            Some(a) => match t.class_of(a).name.as_str() {
                "hkaSplineCompressedAnimation" => Animation::SplineCompressed(read_spline(t, a)?),
                other => Animation::Other { class: other.to_owned() },
            },
        };
        let original_skeleton_name = t.string(obj, "originalSkeletonName").ok().map(str::to_owned);
        Ok(Self { original_skeleton_name, track_to_bone, additive, animation })
    }

    /// Bone driven by a track (identity mapping when the table is empty), `None` when out of the skeleton.
    pub fn bone_of_track(&self, track: usize, bone_count: usize) -> Option<usize> {
        let b = if self.track_to_bone.is_empty() { track as i64 } else { *self.track_to_bone.get(track)? as i64 };
        (b >= 0 && (b as usize) < bone_count).then_some(b as usize)
    }
}

fn read_spline(t: &Tagfile, a: ObjId) -> Result<SplineCompressedAnimation> {
    let tracks = t.int(a, "numberOfTransformTracks")?;
    let data = t.ints(a, "data")?;
    // every track owns 4 mask bytes of the data: a count above the data's size is a lie, and the loops over the tracks would run to 2^63
    let tracks = usize::try_from(tracks).ok().filter(|&n| n <= data.len()).ok_or_else(|| FormatError::invalid(F, format!("numberOfTransformTracks {tracks} for {} bytes of data", data.len())))?;
    Ok(SplineCompressedAnimation {
        duration: t.real(a, "duration")?,
        number_of_transform_tracks: tracks,
        num_frames: t.int(a, "numFrames")?,
        num_blocks: t.int(a, "numBlocks")?,
        max_frames_per_block: t.int(a, "maxFramesPerBlock")?,
        mask_and_quantization_size: t.int(a, "maskAndQuantizationSize")? as u32,
        block_inverse_duration: t.real(a, "blockInverseDuration")?,
        frame_duration: t.real(a, "frameDuration")?,
        block_offsets: t.ints(a, "blockOffsets")?.into_iter().map(|v| v as u32).collect(),
        data: data.into_iter().map(|v| v as u8).collect(),
    })
}

/// `hkaAnimationContainer`: skeletons and bindings.
#[derive(Clone, Debug, PartialEq)]
pub struct AnimationContainer {
    pub skeletons: Vec<Skeleton>,
    pub bindings: Vec<AnimationBinding>,
}

impl AnimationContainer {
    /// Reads a Havok tagfile and its `hkaAnimationContainer`.
    pub fn from_havok(bytes: &[u8]) -> Result<Self> {
        let t = Tagfile::read(bytes)?;
        let c = t.find_variant("hkaAnimationContainer")?;
        let skeletons = t
            .objects_of(c, "skeletons")?
            .into_iter()
            .map(|s| s.ok_or_else(|| FormatError::invalid(F, "null skeleton")).and_then(|s| Skeleton::from_tagfile(&t, s)))
            .collect::<Result<Vec<_>>>()?;
        let bindings = t
            .objects_of(c, "bindings")?
            .into_iter()
            .map(|b| b.ok_or_else(|| FormatError::invalid(F, "null binding")).and_then(|b| AnimationBinding::from_tagfile(&t, b)))
            .collect::<Result<Vec<_>>>()?;
        Ok(Self { skeletons, bindings })
    }
}
