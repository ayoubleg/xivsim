#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShapeKind {
    /// Circle, ring (r0 > 0) or cone / donut slice (a0..a1), overlay `fan`.
    Fan,
    /// Segment or thick line (`half_width` 0 = thin), with optional arrow ends.
    Line,
    /// Zero-radius circle: a dot.
    Dot,
    Text,
}

/// A resolved drawing: XIV floor coordinates (x, z), h the height. ABGR colours.
#[derive(Clone, Debug, PartialEq)]
pub struct Shape {
    pub kind: ShapeKind,
    pub x: f32,
    pub z: f32,
    pub h: f32,
    pub x2: f32,
    pub z2: f32,
    /// Fan: inner / outer radius and angles (clockwise, radians). Line: half width.
    pub r0: f32,
    pub r1: f32,
    pub a0: f32,
    pub a1: f32,
    pub half_width: f32,
    pub thick: f32,
    pub color: u32,
    pub filled: bool,
    pub fill_intensity: Option<f32>,
    /// Line ends: 0 none, otherwise an arrow / ball (LineEndA / LineEndB).
    pub end_a: i32,
    pub end_b: i32,
    pub text: String,
    pub text_color: u32,
    pub text_bg: u32,
    pub text_scale: f32,
}

