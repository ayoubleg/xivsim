//! Layers and instance objects shared by `.lgb` (level layout) and `.sgb` (shared group) files.
//!
//! Origin: ported from Lumina 7.7.2 (MIT licence, (c) NotAdam and contributors), `Lumina.Data.Parsing.Layer.LayerCommon`
//! (`Layer.Read`, `InstanceObject.Read` and the `*InstanceObject.Read` of the types parsed below), read with ilspycmd
//! from the package the C# tools use (`Waju-Sims/tools/XivExport`, `tools/collect`). Field names are Lumina's. The
//! trusted C# usage is `XivExport/Program.cs:718-747` (`ToMatrix`, `AddInstances`): see [`Transform::matrix`].
//!
//! Offsets: every "string offset" field is an `i32` relative to a base (Lumina `ReadStringOffset(base)`): the layer
//! start for layer fields, the instance start for instance fields (Lumina passes `position - 48`, the instance start,
//! to the type-specific readers, which start 48 bytes into the instance).
//!
//! Nothing is dropped: the files keep their bytes (`raw`), every instance records its absolute offset, so fields this
//! reader does not name (the "V700" tail of lights, `ref/model_port/14_level_lights_to_engine.md` §1; shared-group
//! overrides and move paths; the types Lumina parses that rendering does not need) stay readable from the raw bytes.

use crate::bytes::{f32_at, i32_at, u16_at, u32_at, u8_at};
use crate::cursor::c_string;
use crate::{FormatError, Result};

/// `LayerEntryType` (Lumina) of the instance types read here; the others are kept as [`InstanceKind::Other`].
pub mod asset_type {
    pub const BG: u32 = 1;
    pub const LAY_LIGHT: u32 = 3;
    pub const VFX: u32 = 4;
    pub const POSITION_MARKER: u32 = 5;
    pub const SHARED_GROUP: u32 = 6;
    pub const SOUND: u32 = 7;
    pub const MAP_RANGE: u32 = 43;
    pub const EVENT_OBJECT: u32 = 45;
    pub const ENV_LOCATION: u32 = 47;
    pub const COLLISION_BOX: u32 = 57;

    /// Lumina's enum name (for dumps comparable with the C# output, which prints the enum).
    pub fn name(t: u32) -> &'static str {
        match t {
            0 => "AssetNone",
            1 => "BG",
            2 => "Attribute",
            3 => "LayLight",
            4 => "VFX",
            5 => "PositionMarker",
            6 => "SharedGroup",
            7 => "Sound",
            8 => "EventNPC",
            9 => "BattleNPC",
            10 => "RoutePath",
            11 => "Character",
            12 => "Aetheryte",
            13 => "EnvSet",
            14 => "Gathering",
            15 => "HelperObject",
            16 => "Treasure",
            40 => "PopRange",
            41 => "ExitRange",
            43 => "MapRange",
            44 => "NaviMeshRange",
            45 => "EventObject",
            47 => "EnvLocation",
            49 => "EventRange",
            51 => "QuestMarker",
            57 => "CollisionBox",
            58 => "DoorRange",
            59 => "LineVFX",
            65 => "ClientPath",
            66 => "ServerPath",
            67 => "GimmickRange",
            68 => "TargetMarker",
            69 => "ChairMarker",
            70 => "ClickableRange",
            71 => "PrefetchRange",
            72 => "FateRange",
            _ => "Unknown",
        }
    }
}

/// Size of the common instance header (asset type, id, name offset, transform): the type-specific part starts here.
pub const INSTANCE_HEADER: usize = 48;

/// `Common.Transformation`: translation, Euler rotation in radians (X, Y, Z), scale.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Transform {
    pub translation: [f32; 3],
    pub rotation: [f32; 3],
    pub scale: [f32; 3],
}

/// 4x4 matrix, column-major (`m[col * 4 + row]`), column vectors (`p' = M p`).
pub type Mat4 = [f32; 16];

pub const IDENTITY: Mat4 = [1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0];

/// `a * b` (apply `b` first).
pub fn mat_mul(a: &Mat4, b: &Mat4) -> Mat4 {
    let mut r = [0.0f32; 16];
    for c in 0..4 {
        for row in 0..4 {
            let mut s = 0.0;
            for k in 0..4 {
                s += a[k * 4 + row] * b[c * 4 + k];
            }
            r[c * 4 + row] = s;
        }
    }
    r
}

/// Point transform.
pub fn mat_point(m: &Mat4, p: [f32; 3]) -> [f32; 3] {
    [
        m[0] * p[0] + m[4] * p[1] + m[8] * p[2] + m[12],
        m[1] * p[0] + m[5] * p[1] + m[9] * p[2] + m[13],
        m[2] * p[0] + m[6] * p[1] + m[10] * p[2] + m[14],
    ]
}

/// Direction transform (no translation).
pub fn mat_vector(m: &Mat4, v: [f32; 3]) -> [f32; 3] {
    [m[0] * v[0] + m[4] * v[1] + m[8] * v[2], m[1] * v[0] + m[5] * v[1] + m[9] * v[2], m[2] * v[0] + m[6] * v[1] + m[10] * v[2]]
}

impl Transform {
    /// Local-to-parent matrix `T * Rz * Ry * Rx * S` (column vectors). Source: `XivExport/Program.cs:718-724`,
    /// `Scale * RotX * RotY * RotZ * Translation` with System.Numerics row vectors, the same product read backwards.
    /// The engine's Euler -> quaternion (`14_level_lights_to_engine.md` §5, `14079a390`) is the same order
    /// (`q = qz * qy * qx`).
    pub fn matrix(&self) -> Mat4 {
        let [tx, ty, tz] = self.translation;
        let [rx, ry, rz] = self.rotation;
        let [sx, sy, sz] = self.scale;
        let (sa, ca) = rx.sin_cos();
        let (sb, cb) = ry.sin_cos();
        let (sc, cc) = rz.sin_cos();
        // R = Rz * Ry * Rx (rows)
        let r = [
            [cc * cb, cc * sb * sa - sc * ca, cc * sb * ca + sc * sa],
            [sc * cb, sc * sb * sa + cc * ca, sc * sb * ca - cc * sa],
            [-sb, cb * sa, cb * ca],
        ];
        [
            r[0][0] * sx,
            r[1][0] * sx,
            r[2][0] * sx,
            0.0,
            r[0][1] * sy,
            r[1][1] * sy,
            r[2][1] * sy,
            0.0,
            r[0][2] * sz,
            r[1][2] * sz,
            r[2][2] * sz,
            0.0,
            tx,
            ty,
            tz,
            1.0,
        ]
    }

    /// Rotation quaternion `(x, y, z, w)` of the Euler angles, the engine's formula (`14_level_lights_to_engine.md` §5).
    pub fn quaternion(&self) -> [f32; 4] {
        let (sa, ca) = (self.rotation[0] * 0.5).sin_cos();
        let (sb, cb) = (self.rotation[1] * 0.5).sin_cos();
        let (sc, cc) = (self.rotation[2] * 0.5).sin_cos();
        [
            cc * cb * sa - sc * sb * ca,
            sc * cb * sa + cc * sb * ca,
            sc * cb * ca - cc * sb * sa,
            cc * cb * ca + sc * sb * sa,
        ]
    }
}

/// `BGInstanceObject`: a static model.
#[derive(Clone, Debug, PartialEq)]
pub struct BgInstance {
    pub asset_path: String,
    pub collision_asset_path: String,
    pub collision_type: i32,
    pub attribute_mask: u32,
    pub attribute: u32,
    pub collision_config: i32,
    /// Bytes `o+24..32` (0 on every BG instance of TEA and DSR): not read by the engine, which reads the four fields
    /// below from `o+32` on (`docs/tech/npc-re/chara-visibility-exe.md` section 0 quater A).
    pub reserved: [u8; 8],
    /// Byte `o+32`: the model is drawn (1) or not (0).
    pub is_visible: u8,
    /// Byte `o+33`: casts a shadow: 1 yes, 0 no, 2 unchanged (the model's own default).
    pub render_shadow_enabled: u8,
    /// Byte `o+34`: casts a light shadow, same coding.
    pub render_light_shadow_enabled: u8,
    /// Byte `o+35`.
    pub padding: u8,
    /// Float `o+36`: clip distance of the model (0 = the value of the `.mdl`).
    pub render_model_clip_range: f32,
}

/// `LightInstanceObject`. Light types (`14_level_lights_to_engine.md` §1): 1 directional, 2 point, 3 spot, 4 plane,
/// 5 line. The bytes after `merge_group_id` (the "V700" fields of the engine, doc §1 +0x68..+0x8c) stay in the raw file.
#[derive(Clone, Debug, PartialEq)]
pub struct LightInstance {
    pub light_type: i32,
    pub attenuation: f32,
    pub range_rate: f32,
    pub point_light_type: i32,
    pub attenuation_cone_coefficient: f32,
    pub cone_degree: f32,
    pub texture_path: String,
    /// R, G, B, A bytes.
    pub color: [u8; 4],
    pub intensity: f32,
    /// Byte `+0x54` of the instance: bit `0x10` of the engine light's flag word.
    pub follows_directional_light: u8,
    /// Byte `+0x55`: bit `0x20` of the engine light's flag word (read by the engine, role not established).
    pub render_flag_20: u8,
    /// Byte `+0x56`: bit `0x40` of the engine light's flag word (read by the engine, role not established).
    pub render_flag_40: u8,
    /// Byte `+0x57`: not read.
    pub unused_57: u8,
    pub specular_enabled: u8,
    /// Byte `+0x59`: bit `0x08`, the light is a candidate for the level's lighting ("BG shadow").
    pub bg_shadow_enabled: u8,
    /// Byte `+0x5a`: bit `0x04`, the light may take a shadow slot ("character shadow").
    pub character_shadow_enabled: u8,
    /// Byte `+0x5b`: copied to byte `+0x11d` of the engine light (role not established).
    pub render_byte_11d: u8,
    pub shadow_clip_range: f32,
    pub plane_light_rotation_x: f32,
    pub plane_light_rotation_y: f32,
    pub merge_group_id: u16,
    /// The 4 bytes at `+0x68` of the instance (`o+56`, the same bytes as `merge_group_id` and what follows it) as a float:
    /// copied to `+0x110` of the engine light, the weight the engine multiplies the camera distance of a light by when it
    /// ranks the lights for the shadow slots (`chara-visibility-exe.md` section 0 quater A and the ranking).
    pub rank_weight: f32,
}

/// `VFXInstanceObject`: an effect placed in the level.
#[derive(Clone, Debug, PartialEq)]
pub struct VfxInstance {
    pub asset_path: String,
    pub soft_particle_fade_range: f32,
    pub padding: u32,
    /// R, G, B, A bytes.
    pub color: [u8; 4],
    pub is_auto_play: u8,
    pub is_no_far_clip: u8,
    pub padding2: [u8; 2],
    pub fade_near_start: f32,
    pub fade_near_end: f32,
    pub fade_far_start: f32,
    pub fade_far_end: f32,
    pub z_correct: f32,
}

/// `SharedGroupInstanceObject`: an `.sgb` placed with this instance's transform. The override list and the move-path
/// settings are referenced by offset (relative to the instance start) and left in the raw bytes.
#[derive(Clone, Debug, PartialEq)]
pub struct SharedGroupInstance {
    pub asset_path: String,
    pub initial_door_state: i32,
    pub overridden_members_offset: i32,
    pub overridden_members_count: i32,
    pub initial_rotation_state: i32,
    pub random_timeline_auto_play: u8,
    pub random_timeline_loop_playback: u8,
    pub is_collision_controllable_without_eobj: u8,
    pub padding: u8,
    pub bound_client_path_instance_id: u32,
    pub move_path_settings_offset: i32,
    pub not_create_navimesh_door: u8,
    pub padding2: [u8; 3],
    pub initial_transform_state: i32,
    pub initial_color_state: i32,
}

/// `EnvLocationInstanceObject`: the ambient light (`.amb`) and reflection map of a location.
#[derive(Clone, Debug, PartialEq)]
pub struct EnvLocationInstance {
    pub sh_ambient_light_asset_path: String,
    pub env_map_asset_path: String,
}

/// `SoundInstanceObject` (asset type 7): a sound placed in the level. `SEParam` is a block the instance points at
/// (`param_offset`, from the instance start): effect type, flags, and a binary blob (`binaries`) whose fields (range, volume)
/// are not interpreted here (docs/tech/audio.md section 7).
#[derive(Clone, Debug, PartialEq)]
pub struct SoundInstance {
    pub param_offset: i32,
    pub asset_path: String,
    /// `SoundEffectType`: 3 point, 4 point + direction, 5 line, 6 poly line, 7 surface, 8 to 12 obstruction, 13 line controller, 14 polygon.
    pub effect_type: i32,
    pub auto_play: u8,
    pub is_no_far_clip: u8,
    pub point_selection: u32,
    pub binaries: Vec<u8>,
}

/// `MapRangeInstanceObject` (asset type 43): a trigger volume that sets the map, place name, weather and **BGM** of whoever stands in it.
#[derive(Clone, Debug, PartialEq)]
pub struct MapRangeInstance {
    /// `TriggerBoxShape`: 1 box, 2 sphere, 3 cylinder, 4 board, 5 mesh, 6 board both sides.
    pub shape: i32,
    pub priority: i16,
    pub enabled: u8,
    pub map: u32,
    pub place_name_block: u32,
    pub place_name_spot: u32,
    pub weather: u32,
    pub bgm: u32,
    pub bgm_enabled: u8,
    pub bgm_play_zone_in_only: u8,
}

#[derive(Clone, Debug, PartialEq)]
pub enum InstanceKind {
    Bg(BgInstance),
    Light(LightInstance),
    Vfx(VfxInstance),
    SharedGroup(SharedGroupInstance),
    EnvLocation(EnvLocationInstance),
    Sound(SoundInstance),
    MapRange(MapRangeInstance),
    /// Any other asset type: only the common header is interpreted, the rest is in the raw file at `offset + 48`.
    Other,
}

/// One instance object (`InstanceObject`).
#[derive(Clone, Debug, PartialEq)]
pub struct Instance {
    /// Absolute offset of the instance in its file.
    pub offset: usize,
    pub asset_type: u32,
    pub instance_id: u32,
    pub name: String,
    pub transform: Transform,
    pub kind: InstanceKind,
}

/// `LayerSetReferencedList` header and its ids.
#[derive(Clone, Debug, PartialEq)]
pub struct LayerSetReferencedList {
    pub referenced_type: i32,
    pub layer_sets_offset: i32,
    pub layer_set_ids: Vec<u32>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ObSetReferenced {
    pub asset_type: u32,
    pub instance_id: u32,
    pub ob_set_asset_path: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ObSetEnableReferenced {
    pub asset_type: u32,
    pub instance_id: u32,
    pub ob_set_enable: u8,
    pub ob_set_emissive_enable: u8,
    pub padding: [u8; 2],
}

/// One layer (`LayerCommon.Layer`).
#[derive(Clone, Debug, PartialEq)]
pub struct Layer {
    /// Absolute offset of the layer in its file.
    pub offset: usize,
    pub layer_id: u32,
    pub name: String,
    pub instance_objects_offset: i32,
    pub tool_mode_visible: u8,
    pub tool_mode_read_only: u8,
    pub is_bush_layer: u8,
    pub ps3_visible: u8,
    pub layer_set_referenced_list_offset: i32,
    pub festival_id: u16,
    pub festival_phase_id: u16,
    pub is_temporary: u8,
    pub is_housing: u8,
    pub version_mask: u16,
    pub padding: u32,
    pub layer_set_referenced_list: LayerSetReferencedList,
    pub ob_set_referenced: Vec<ObSetReferenced>,
    pub ob_set_enable_referenced: Vec<ObSetEnableReferenced>,
    pub instances: Vec<Instance>,
}

pub(crate) fn short(format: &'static str, what: &str, off: usize, size: usize) -> FormatError {
    FormatError::invalid(format, format!("{what} at offset {off} is past the end of the file (size {size})"))
}

pub(crate) struct Rd<'a> {
    pub d: &'a [u8],
    pub format: &'static str,
}

impl<'a> Rd<'a> {
    pub fn u8(&self, off: usize, what: &str) -> Result<u8> {
        u8_at(self.d, off).ok_or_else(|| short(self.format, what, off, self.d.len()))
    }
    pub fn u16(&self, off: usize, what: &str) -> Result<u16> {
        u16_at(self.d, off).ok_or_else(|| short(self.format, what, off, self.d.len()))
    }
    pub fn u32(&self, off: usize, what: &str) -> Result<u32> {
        u32_at(self.d, off).ok_or_else(|| short(self.format, what, off, self.d.len()))
    }
    pub fn i32(&self, off: usize, what: &str) -> Result<i32> {
        i32_at(self.d, off).ok_or_else(|| short(self.format, what, off, self.d.len()))
    }
    pub fn f32(&self, off: usize, what: &str) -> Result<f32> {
        f32_at(self.d, off).ok_or_else(|| short(self.format, what, off, self.d.len()))
    }
    pub fn f32s<const N: usize>(&self, off: usize, what: &str) -> Result<[f32; N]> {
        let mut a = [0.0; N];
        for (i, v) in a.iter_mut().enumerate() {
            *v = self.f32(off + 4 * i, what)?;
        }
        Ok(a)
    }
    /// `base + offset` where `offset` is a signed field; an address outside the file is an error.
    pub fn rel(&self, base: usize, offset: i32, what: &str) -> Result<usize> {
        let a = base as i64 + offset as i64;
        if a < 0 || a as usize > self.d.len() {
            return Err(FormatError::invalid(self.format, format!("{what}: offset {offset} from {base} leaves the file (size {})", self.d.len())));
        }
        Ok(a as usize)
    }
    /// Lumina `ReadStringOffset(base)`: the `i32` at `field` is the string's offset from `base`.
    pub fn string_at(&self, field: usize, base: usize, what: &str) -> Result<String> {
        let o = self.i32(field, what)?;
        let a = self.rel(base, o, what)?;
        Ok(c_string(self.d, a))
    }
}

impl Instance {
    pub(crate) fn read(r: &Rd, pos: usize) -> Result<Instance> {
        let asset_type = r.u32(pos, "instance asset type")?;
        let instance_id = r.u32(pos + 4, "instance id")?;
        let name = r.string_at(pos + 8, pos, "instance name")?;
        let transform = Transform {
            translation: r.f32s::<3>(pos + 12, "instance translation")?,
            rotation: r.f32s::<3>(pos + 24, "instance rotation")?,
            scale: r.f32s::<3>(pos + 36, "instance scale")?,
        };
        let o = pos + INSTANCE_HEADER;
        let kind = match asset_type {
            asset_type::BG => InstanceKind::Bg(BgInstance {
                asset_path: r.string_at(o, pos, "BG asset path")?,
                collision_asset_path: r.string_at(o + 4, pos, "BG collision path")?,
                collision_type: r.i32(o + 8, "BG collision type")?,
                attribute_mask: r.u32(o + 12, "BG attribute mask")?,
                attribute: r.u32(o + 16, "BG attribute")?,
                collision_config: r.i32(o + 20, "BG collision config")?,
                reserved: std::array::from_fn(|i| r.u8(o + 24 + i, "BG reserved").unwrap_or(0)),
                is_visible: r.u8(o + 32, "BG visible")?,
                render_shadow_enabled: r.u8(o + 33, "BG shadow")?,
                render_light_shadow_enabled: r.u8(o + 34, "BG light shadow")?,
                padding: r.u8(o + 35, "BG padding")?,
                render_model_clip_range: r.f32(o + 36, "BG clip range")?,
            }),
            asset_type::LAY_LIGHT => InstanceKind::Light(LightInstance {
                light_type: r.i32(o, "light type")?,
                attenuation: r.f32(o + 4, "light attenuation")?,
                range_rate: r.f32(o + 8, "light range rate")?,
                point_light_type: r.i32(o + 12, "point light type")?,
                attenuation_cone_coefficient: r.f32(o + 16, "light cone coefficient")?,
                cone_degree: r.f32(o + 20, "light cone degree")?,
                texture_path: r.string_at(o + 24, pos, "light texture path")?,
                color: [r.u8(o + 28, "light colour")?, r.u8(o + 29, "light colour")?, r.u8(o + 30, "light colour")?, r.u8(o + 31, "light colour")?],
                intensity: r.f32(o + 32, "light intensity")?,
                follows_directional_light: r.u8(o + 36, "light follows directional")?,
                render_flag_20: r.u8(o + 37, "light flag 0x20")?,
                render_flag_40: r.u8(o + 38, "light flag 0x40")?,
                unused_57: r.u8(o + 39, "light unused")?,
                specular_enabled: r.u8(o + 40, "light specular")?,
                bg_shadow_enabled: r.u8(o + 41, "light bg shadow")?,
                character_shadow_enabled: r.u8(o + 42, "light character shadow")?,
                render_byte_11d: r.u8(o + 43, "light byte 11d")?,
                shadow_clip_range: r.f32(o + 44, "light shadow clip")?,
                plane_light_rotation_x: r.f32(o + 48, "plane light rotation")?,
                plane_light_rotation_y: r.f32(o + 52, "plane light rotation")?,
                merge_group_id: r.u16(o + 56, "light merge group")?,
                rank_weight: r.f32(o + 56, "light rank weight")?,
            }),
            asset_type::VFX => InstanceKind::Vfx(VfxInstance {
                asset_path: r.string_at(o, pos, "VFX asset path")?,
                soft_particle_fade_range: r.f32(o + 4, "VFX soft fade")?,
                padding: r.u32(o + 8, "VFX padding")?,
                color: [r.u8(o + 12, "VFX colour")?, r.u8(o + 13, "VFX colour")?, r.u8(o + 14, "VFX colour")?, r.u8(o + 15, "VFX colour")?],
                is_auto_play: r.u8(o + 16, "VFX auto play")?,
                is_no_far_clip: r.u8(o + 17, "VFX no far clip")?,
                padding2: [r.u8(o + 18, "VFX padding")?, r.u8(o + 19, "VFX padding")?],
                fade_near_start: r.f32(o + 20, "VFX fade")?,
                fade_near_end: r.f32(o + 24, "VFX fade")?,
                fade_far_start: r.f32(o + 28, "VFX fade")?,
                fade_far_end: r.f32(o + 32, "VFX fade")?,
                z_correct: r.f32(o + 36, "VFX z correct")?,
            }),
            asset_type::SHARED_GROUP => InstanceKind::SharedGroup(SharedGroupInstance {
                asset_path: r.string_at(o, pos, "shared group asset path")?,
                initial_door_state: r.i32(o + 4, "SG door state")?,
                overridden_members_offset: r.i32(o + 8, "SG overrides")?,
                overridden_members_count: r.i32(o + 12, "SG override count")?,
                initial_rotation_state: r.i32(o + 16, "SG rotation state")?,
                random_timeline_auto_play: r.u8(o + 20, "SG timeline auto play")?,
                random_timeline_loop_playback: r.u8(o + 21, "SG timeline loop")?,
                is_collision_controllable_without_eobj: r.u8(o + 22, "SG collision")?,
                padding: r.u8(o + 23, "SG padding")?,
                bound_client_path_instance_id: r.u32(o + 24, "SG client path")?,
                move_path_settings_offset: r.i32(o + 28, "SG move path")?,
                not_create_navimesh_door: r.u8(o + 32, "SG navimesh door")?,
                padding2: [r.u8(o + 33, "SG padding")?, r.u8(o + 34, "SG padding")?, r.u8(o + 35, "SG padding")?],
                initial_transform_state: r.i32(o + 36, "SG transform state")?,
                initial_color_state: r.i32(o + 40, "SG colour state")?,
            }),
            asset_type::ENV_LOCATION => InstanceKind::EnvLocation(EnvLocationInstance {
                sh_ambient_light_asset_path: r.string_at(o, pos, "env location ambient path")?,
                env_map_asset_path: r.string_at(o + 4, pos, "env location map path")?,
            }),
            asset_type::SOUND => {
                // Lumina: SoundEffectParam (i32) at o, AssetPath (offset from the instance start) at o + 4, the SEParam block at
                // instance start + SoundEffectParam: type i32, AutoPlay u8, IsNoFarClip u8, 2 padding, Binary (offset from the block)
                // i32, BinaryCount i32, PointSelection u32.
                let param_offset = r.i32(o, "sound effect param")?;
                let p = r.rel(pos, param_offset, "sound effect param block")?;
                let bin = r.i32(p + 8, "SEParam binary offset")?;
                let count = r.i32(p + 12, "SEParam binary count")?;
                if !(0..=1_000_000).contains(&count) {
                    return Err(FormatError::invalid(r.format, format!("SEParam binary count {count}")));
                }
                let b = r.rel(p, bin, "SEParam binaries")?;
                let binaries = r.d.get(b..b + count as usize).ok_or_else(|| short(r.format, "SEParam binaries", b, r.d.len()))?.to_vec();
                InstanceKind::Sound(SoundInstance {
                    param_offset,
                    asset_path: r.string_at(o + 4, pos, "sound asset path")?,
                    effect_type: r.i32(p, "SEParam type")?,
                    auto_play: r.u8(p + 4, "SEParam auto play")?,
                    is_no_far_clip: r.u8(p + 5, "SEParam no far clip")?,
                    point_selection: r.u32(p + 16, "SEParam point selection")?,
                    binaries,
                })
            }
            asset_type::MAP_RANGE => InstanceKind::MapRange(MapRangeInstance {
                shape: r.i32(o, "map range shape")?,
                priority: r.u16(o + 4, "map range priority")? as i16,
                enabled: r.u8(o + 6, "map range enabled")?,
                map: r.u32(o + 12, "map range map")?,
                place_name_block: r.u32(o + 16, "map range place name block")?,
                place_name_spot: r.u32(o + 20, "map range place name spot")?,
                weather: r.u32(o + 24, "map range weather")?,
                bgm: r.u32(o + 28, "map range BGM")?,
                bgm_enabled: r.u8(o + 48, "map range BGM enabled")?,
                bgm_play_zone_in_only: r.u8(o + 51, "map range BGM zone in only")?,
            }),
            _ => InstanceKind::Other,
        };
        Ok(Instance { offset: pos, asset_type, instance_id, name, transform, kind })
    }
}

impl Layer {
    pub(crate) fn read(r: &Rd, pos: usize) -> Result<Layer> {
        let layer_id = r.u32(pos, "layer id")?;
        let name = r.string_at(pos + 4, pos, "layer name")?;
        let instance_objects_offset = r.i32(pos + 8, "layer instance offset")?;
        let instance_count = r.i32(pos + 12, "layer instance count")?;
        let layer_set_referenced_list_offset = r.i32(pos + 20, "layer set list offset")?;
        let ob_off = r.i32(pos + 36, "OB set list offset")?;
        let ob_count = r.i32(pos + 40, "OB set count")?;
        let obe_off = r.i32(pos + 44, "OB set enable list offset")?;
        let obe_count = r.i32(pos + 48, "OB set enable count")?;
        for (n, what) in [(instance_count, "instance count"), (ob_count, "OB set count"), (obe_count, "OB set enable count")] {
            if !(0..=1_000_000).contains(&n) {
                return Err(FormatError::invalid(r.format, format!("layer {layer_id}: {what} {n}")));
            }
        }
        let table = r.rel(pos, instance_objects_offset, "instance table")?;
        let mut instances = Vec::with_capacity(instance_count as usize);
        for i in 0..instance_count as usize {
            let o = r.i32(table + 4 * i, "instance offset")?;
            let at = r.rel(table, o, "instance")?;
            instances.push(Instance::read(r, at)?);
        }
        let lsr = r.rel(pos, layer_set_referenced_list_offset, "layer set list")?;
        let referenced_type = r.i32(lsr, "layer set type")?;
        let layer_sets_offset = r.i32(lsr + 4, "layer set ids offset")?;
        let ls_count = r.i32(lsr + 8, "layer set count")?;
        if !(0..=1_000_000).contains(&ls_count) {
            return Err(FormatError::invalid(r.format, format!("layer {layer_id}: layer set count {ls_count}")));
        }
        let ids_at = r.rel(pos, layer_sets_offset, "layer set ids")?;
        let layer_set_ids = (0..ls_count as usize).map(|i| r.u32(ids_at + 4 * i, "layer set id")).collect::<Result<Vec<_>>>()?;
        let ob_at = r.rel(pos, ob_off, "OB set list")?;
        let mut ob_set_referenced = Vec::with_capacity(ob_count as usize);
        for i in 0..ob_count as usize {
            let p = ob_at + 12 * i;
            ob_set_referenced.push(ObSetReferenced {
                asset_type: r.u32(p, "OB set asset type")?,
                instance_id: r.u32(p + 4, "OB set instance")?,
                ob_set_asset_path: r.string_at(p + 8, p, "OB set path")?,
            });
        }
        let obe_at = r.rel(pos, obe_off, "OB set enable list")?;
        let mut ob_set_enable_referenced = Vec::with_capacity(obe_count as usize);
        for i in 0..obe_count as usize {
            let p = obe_at + 12 * i;
            ob_set_enable_referenced.push(ObSetEnableReferenced {
                asset_type: r.u32(p, "OB enable asset type")?,
                instance_id: r.u32(p + 4, "OB enable instance")?,
                ob_set_enable: r.u8(p + 8, "OB enable")?,
                ob_set_emissive_enable: r.u8(p + 9, "OB emissive enable")?,
                padding: [r.u8(p + 10, "OB padding")?, r.u8(p + 11, "OB padding")?],
            });
        }
        Ok(Layer {
            offset: pos,
            layer_id,
            name,
            instance_objects_offset,
            tool_mode_visible: r.u8(pos + 16, "layer flags")?,
            tool_mode_read_only: r.u8(pos + 17, "layer flags")?,
            is_bush_layer: r.u8(pos + 18, "layer flags")?,
            ps3_visible: r.u8(pos + 19, "layer flags")?,
            layer_set_referenced_list_offset,
            festival_id: r.u16(pos + 24, "festival id")?,
            festival_phase_id: r.u16(pos + 26, "festival phase")?,
            is_temporary: r.u8(pos + 28, "layer temporary")?,
            is_housing: r.u8(pos + 29, "layer housing")?,
            version_mask: r.u16(pos + 30, "layer version mask")?,
            padding: r.u32(pos + 32, "layer padding")?,
            layer_set_referenced_list: LayerSetReferencedList { referenced_type, layer_sets_offset, layer_set_ids },
            ob_set_referenced,
            ob_set_enable_referenced,
            instances,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matrix_matches_the_engine_quaternion() {
        let t = Transform { translation: [1.0, 2.0, 3.0], rotation: [1.0349, 1.1146, -0.4898], scale: [1.0, 1.0, 1.0] };
        let m = t.matrix();
        // spot axis (0, 0, 1) of the ceiling spot (14_level_lights_to_engine.md section 5): (0, -0.974, 0.225)
        let a = mat_vector(&m, [0.0, 0.0, 1.0]);
        assert!((a[0] - 0.0).abs() < 0.01 && (a[1] + 0.974).abs() < 0.002 && (a[2] - 0.225).abs() < 0.002, "{a:?}");
        // same axis through the quaternion
        let [x, y, z, w] = t.quaternion();
        let v = [0.0f32, 0.0, 1.0];
        // v' = v + 2 w (q x v) + 2 q x (q x v)
        let q = [x, y, z];
        let cross = |a: [f32; 3], b: [f32; 3]| [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]];
        let c1 = cross(q, v);
        let c2 = cross(q, c1);
        let r = [v[0] + 2.0 * (w * c1[0] + c2[0]), v[1] + 2.0 * (w * c1[1] + c2[1]), v[2] + 2.0 * (w * c1[2] + c2[2])];
        for k in 0..3 {
            assert!((r[k] - a[k]).abs() < 1e-5, "{r:?} {a:?}");
        }
        assert_eq!(mat_point(&m, [0.0; 3]), [1.0, 2.0, 3.0]);
    }

    #[test]
    fn mat_mul_applies_right_first() {
        let t = Transform { translation: [5.0, 0.0, 0.0], rotation: [0.0, std::f32::consts::FRAC_PI_2, 0.0], scale: [2.0, 2.0, 2.0] };
        let p = mat_point(&mat_mul(&IDENTITY, &t.matrix()), [1.0, 0.0, 0.0]);
        // scale 2 -> (2,0,0); rotate +90 deg about Y (right-handed: x -> -z) -> (0,0,-2); translate -> (5,0,-2)
        assert!((p[0] - 5.0).abs() < 1e-5 && p[1].abs() < 1e-5 && (p[2] + 2.0).abs() < 1e-5, "{p:?}");
    }
}
