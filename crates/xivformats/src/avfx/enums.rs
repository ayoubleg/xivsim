//! Names of the AVFX enumerations.
//!
//! Port of `Waju-Sims/tools/XivExport/Vfx/Avfx/AvfxEnums.cs` (values from VFXEditor, MIT, 0ceal0t:
//! `VFXEditor/Formats/AvfxFormat/Base/Enums.cs`). The readers keep the raw integers; these names are for tools and
//! debug output only (never user-visible text: the UI goes through i18n keys).

pub const PARTICLE_TYPE: &[&str] = &[
    "Parameter", "Powder", "Windmill", "Line", "Laser", "Model", "Polyline", "Reserve0", "Quad", "Polygon", "Decal",
    "DecalRing", "Disc", "LightModel", "ModelSkin", "Dissolve",
];

pub const EMITTER_TYPE: &[&str] = &["Point", "Cone", "ConeModel", "SphereModel", "CylinderModel", "Model", "Unknown"];

pub const DRAW_MODE: &[&str] = &[
    "Blend", "Multiply", "Add", "Subtract", "Screen", "Reverse", "Min", "Max", "Opacity", "Unknown_Multiply_9",
    "Unknown_Add_10", "Unknown_Subtract_11", "Unknown_Screen_12",
];

pub const ROTATION_DIRECTION_BASE: &[&str] = &[
    "X", "Y", "Z", "MoveDirection", "BillboardAxisY", "ScreenBillboard", "CameraBillboard", "MoveDirectionBillboard",
    "CameraBillboardAxisY", "TreeBillboard", "None",
];

/// -1 = None (CrC only).
pub const CURVE_BEHAVIOR: &[&str] = &["Const", "Repeat", "Add"];

pub const KEY_TYPE: &[&str] = &["Spline", "Linear", "Step"];

pub const RANDOM_TYPE: &[&str] =
    &["FirstPlusMinus", "FirstPlus", "FirstMinus", "AlwaysPlusMinus", "AlwaysPlus", "AlwaysMinus"];

pub const EFFECTOR_TYPE: &[&str] = &[
    "PointLight", "DirectionalLight", "Reserve2", "ChromaticAberration", "GaussianBlur", "DirectionalBlur",
    "CameraQuake_Variable", "RadialBlur", "BlackHole", "CameraQuake",
];

pub const BINDER_TYPE: &[&str] = &["Point", "Linear", "Spline", "Camera", "LinearAdjust"];

pub const BIND_POINT: &[&str] = &["Caster", "Target"];

pub const BIND_TARGET_POINT: &[&str] = &["Origin", "FitGround", "DamageCircle", "ByName"];

/// Particle type values (`PrVT`), named for code that switches on them.
pub mod particle_type {
    pub const PARAMETER: i32 = 0;
    pub const POWDER: i32 = 1;
    pub const WINDMILL: i32 = 2;
    pub const LINE: i32 = 3;
    pub const LASER: i32 = 4;
    pub const MODEL: i32 = 5;
    pub const POLYLINE: i32 = 6;
    pub const QUAD: i32 = 8;
    pub const POLYGON: i32 = 9;
    pub const DECAL: i32 = 10;
    pub const DECAL_RING: i32 = 11;
    pub const DISC: i32 = 12;
    pub const LIGHT_MODEL: i32 = 13;
    pub const MODEL_SKIN: i32 = 14;
    pub const DISSOLVE: i32 = 15;
}

/// Name for a value of an enum table, or `None` for -1, or `Unknown_<n>` out of range (AvfxEnums.cs `Name`).
pub fn name(table: &[&str], value: i32) -> String {
    if value >= 0 && (value as usize) < table.len() {
        table[value as usize].to_string()
    } else if value == -1 {
        "None".to_string()
    } else {
        format!("Unknown_{value}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn names() {
        assert_eq!(name(PARTICLE_TYPE, particle_type::LIGHT_MODEL), "LightModel");
        assert_eq!(name(DRAW_MODE, -1), "None");
        assert_eq!(name(BIND_POINT, 7), "Unknown_7");
    }
}
