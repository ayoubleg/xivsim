// PlateMaterial (ENGINE-CONSTRAINTS.md §3): one signed distance function draws every plate of the interface
// (direction Strike x FFXIV, docs/tech/ui.md):
//   - cut-corner plate (shape.x = 0): the corners whose node border radius is > 0 are cut at 45 degrees by that many
//     pixels (the radius is only a carrier: the node's `BorderRadius` gives per-corner sizes already resolved to
//     physical pixels and scaled by `UiScale`);
//   - rounded rectangle (shape.x = 3): the FFXIV theme; corner radius = the node's `BorderRadius`;
//   - hexagon (shape.x = 1): every corner cut from the side's middle, horizontal extent = top-left radius;
//   - slanted plate (shape.x = 2): parallelogram leaning right, horizontal slant = top-left radius (Strike buttons,
//     tabs, chips, tokens; the text stays upright);
//   - thin light edge: a band of the node's left border width inside the outline, brighter at the top and dimmer at
//     the bottom (shape.y = 1), the FFXIV window frame;
//   - fill: vertical gradient top -> bottom, plus a soft light sheen under the top edge (shape.z = strength);
//   - hard offset shadow (shape.w = offset px): the same shape translated down-right, drawn inside the node (the plate
//     itself is shrunk by the offset; `Kit::plate` pads the node accordingly), Strike's "printed" shadow.
// Antialiasing: smoothstep over one pixel of the distance, as bevy_ui's ui.wesl does for rounded corners.

import bevy_ui_render::ui_vertex_output::UiVertexOutput;

@group(1) @binding(0) var<uniform> fill_top: vec4<f32>;
@group(1) @binding(1) var<uniform> fill_bottom: vec4<f32>;
@group(1) @binding(2) var<uniform> edge_bright: vec4<f32>;
@group(1) @binding(3) var<uniform> edge_dim: vec4<f32>;
@group(1) @binding(4) var<uniform> shape: vec4<f32>;
@group(1) @binding(5) var<uniform> shadow: vec4<f32>;
// x: shadow offset px (<= shape.w, the room reserved in the node); a pressed control slides into its shadow
@group(1) @binding(6) var<uniform> extra: vec4<f32>;

fn cut(p: vec2<f32>, a: vec2<f32>, n: vec2<f32>) -> f32 {
    return dot(p - a, normalize(n));
}

// signed distance (px, < 0 inside) of the plate of half size h centred on the origin, y down
fn plate_sdf(p: vec2<f32>, h: vec2<f32>, r: vec4<f32>, kind: f32) -> f32 {
    let q = abs(p) - h;
    var d = max(q.x, q.y);
    if (kind > 2.5) {
        // rounded rectangle (shape.x = 3): per-corner radii from the node (top-left, top-right, bottom-right, bottom-left)
        var rr = r.x;
        if (p.x >= 0.0 && p.y < 0.0) { rr = r.y; }
        if (p.x >= 0.0 && p.y >= 0.0) { rr = r.z; }
        if (p.x < 0.0 && p.y >= 0.0) { rr = r.w; }
        rr = min(rr, min(h.x, h.y));
        let qr = q + vec2<f32>(rr);
        d = min(max(qr.x, qr.y), 0.0) + length(max(qr, vec2<f32>(0.0))) - rr;
    } else if (kind > 1.5) {
        let s = min(max(r.x, 0.0), h.x);
        // left side: from the bottom-left corner up to (-h.x + s, -h.y); right side: mirrored
        d = max(d, cut(p, vec2<f32>(-h.x + s, -h.y), vec2<f32>(-2.0 * h.y, -s)));
        d = max(d, cut(p, vec2<f32>(h.x - s, h.y), vec2<f32>(2.0 * h.y, s)));
    } else if (kind > 0.5) {
        let cx = max(r.x, 0.001);
        let cy = h.y;
        d = max(d, cut(p, vec2<f32>(-h.x + cx, -h.y), vec2<f32>(-cy, -cx)));
        d = max(d, cut(p, vec2<f32>(h.x - cx, -h.y), vec2<f32>(cy, -cx)));
        d = max(d, cut(p, vec2<f32>(h.x - cx, h.y), vec2<f32>(cy, cx)));
        d = max(d, cut(p, vec2<f32>(-h.x + cx, h.y), vec2<f32>(-cy, cx)));
    } else {
        if (r.x > 0.0) { d = max(d, cut(p, vec2<f32>(-h.x + r.x, -h.y), vec2<f32>(-1.0, -1.0))); }
        if (r.y > 0.0) { d = max(d, cut(p, vec2<f32>(h.x - r.y, -h.y), vec2<f32>(1.0, -1.0))); }
        if (r.z > 0.0) { d = max(d, cut(p, vec2<f32>(h.x - r.z, h.y), vec2<f32>(1.0, 1.0))); }
        if (r.w > 0.0) { d = max(d, cut(p, vec2<f32>(-h.x + r.w, h.y), vec2<f32>(-1.0, 1.0))); }
    }
    return d;
}

@fragment
fn fragment(in: UiVertexOutput) -> @location(0) vec4<f32> {
    let size = in.size;
    let room = max(shape.w, 0.0);
    let off = clamp(extra.x, 0.0, room);
    // the plate fills the node minus the reserved room; it sits `room - off` from the top-left corner and its shadow
    // `room` from it
    let psize = max(size - vec2<f32>(room), vec2<f32>(1.0));
    let h = psize * 0.5;
    let px = in.uv * size - vec2<f32>(room - off);
    // pixel position from the plate's centre, y down
    let p = px - h;
    let r = in.border_radius_x;
    let d = plate_sdf(p, h, r, shape.x);
    let inside = 1.0 - smoothstep(-0.5, 0.5, d);
    var sh = 0.0;
    if (off > 0.0) {
        let ds = plate_sdf(p - vec2<f32>(off), h, r, shape.x);
        sh = (1.0 - smoothstep(-0.5, 0.5, ds)) * shadow.a;
    }
    if (inside <= 0.0 && sh <= 0.0) {
        discard;
    }
    // edge width: the node's left border in physical pixels (bevy_ui_render 0.20 passes `BorderRect::min_inset`, in
    // pixels despite the "UV space" comment of `UiVertexOutput`)
    let ew = in.border_widths.x;
    let edge_in = 1.0 - smoothstep(-ew - 0.5, -ew + 0.5, d);
    let v = clamp(px.y / psize.y, 0.0, 1.0);
    var ec = edge_bright;
    if (shape.y > 0.5) {
        // bright top edge fading to the dim colour at mid-height (light from above)
        ec = mix(edge_bright, edge_dim, smoothstep(0.0, 0.55, v));
    }
    var fill = mix(fill_top, fill_bottom, v);
    // sheen: a soft light band under the top edge
    if (shape.z > 0.0) {
        let g = exp(-max(px.y - ew, 0.0) / max(psize.y * 0.22, 2.0)) * shape.z;
        fill = vec4<f32>(mix(fill.rgb, vec3<f32>(1.0), g * 0.35), max(fill.a, g * 0.35));
    }
    var c = fill;
    if (ew > 0.0) {
        c = mix(ec, fill, edge_in);
    }
    let a = c.a * inside;
    // plate over its shadow
    let out_a = a + sh * (1.0 - a);
    if (out_a <= 0.0) {
        discard;
    }
    let rgb = (c.rgb * a + shadow.rgb * sh * (1.0 - a)) / out_a;
    return vec4<f32>(rgb, out_a);
}
