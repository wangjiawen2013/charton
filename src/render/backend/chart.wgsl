// Shape shaders. Group 0 holds screen settings; group 1 holds instance data.
//
// Instance records carry geometry and an index into the frame's style table.
// All copies of a run therefore share one paint record instead of repeating
// its colours in every instance, and the fill-only pipelines never evaluate
// the stroke half of a shape shader.

struct Uniforms {
    screen_width: f32,
    screen_height: f32,
    scale_factor: f32,
    _padding: f32,
};

@group(0) @binding(0) var<uniform> uniforms: Uniforms;

struct StyleData {
    fill: u32,
    stroke: u32,
    stroke_width: f32,
    aux: u32,
};

struct PointData {
    x: f32,
    y: f32,
    radius: f32,
    style: u32,
};

struct RectData {
    x: f32,
    y: f32,
    width: f32,
    height: f32,
    style: u32,
};

struct LineData {
    x1: f32,
    y1: f32,
    x2: f32,
    y2: f32,
    style: u32,
};

struct GradientRectData {
    x: f32,
    y: f32,
    width: f32,
    height: f32,
    start_r: f32,
    start_g: f32,
    start_b: f32,
    start_a: f32,
    end_r: f32,
    end_g: f32,
    end_b: f32,
    end_a: f32,
    angle: f32,
    opacity: f32,
};

struct PathPointData {
    x: f32,
    y: f32,
    len: f32,
};

struct PathStyle {
    r: f32,
    g: f32,
    b: f32,
    a: f32,
    thickness: f32,
    dash_start: f32,
    dash_len: f32,
    dash_offset: f32,
};

struct PathArgs {
    start_point_idx: u32,
    style_idx: u32,
    _pad0: u32,
    _pad1: u32,
};

@group(1) @binding(0) var<storage, read> shape_instances: array<PointData>;
@group(1) @binding(0) var<storage, read> rects: array<RectData>;
@group(1) @binding(0) var<storage, read> lines: array<LineData>;
@group(1) @binding(0) var<storage, read> gradient_rects: array<GradientRectData>;
@group(1) @binding(0) var<storage, read> path_points: array<PathPointData>;

@group(1) @binding(1) var<storage, read> styles: array<StyleData>;
@group(1) @binding(1) var<storage, read> path_styles: array<PathStyle>;

@group(1) @binding(2) var<storage, read> shape_path_points: array<PathPointData>;
@group(1) @binding(2) var<storage, read> path_args: array<PathArgs>;

@group(1) @binding(3) var<storage, read> dash_pattern: array<f32>;

// Values passed from the vertex stage to the fragment stage.
struct CircleFillOutput {
    @builtin(position) clip_pos: vec4<f32>,
    @location(0) local_pos: vec2<f32>,
    @location(1) @interpolate(flat) fill_color: vec4<f32>,
    @location(2) @interpolate(flat) radius: f32,
};

struct CircleOutput {
    @builtin(position) clip_pos: vec4<f32>,
    @location(0) local_pos: vec2<f32>,
    @location(1) @interpolate(flat) fill_color: vec4<f32>,
    @location(2) @interpolate(flat) stroke_color: vec4<f32>,
    @location(3) @interpolate(flat) radius: f32,
    @location(4) @interpolate(flat) half_stroke: f32,
};

struct RectFillOutput {
    @builtin(position) clip_pos: vec4<f32>,
    @location(0) local_pos: vec2<f32>,
    @location(1) @interpolate(flat) half_extents: vec2<f32>,
    @location(2) @interpolate(flat) fill_color: vec4<f32>,
};

struct RectOutput {
    @builtin(position) clip_pos: vec4<f32>,
    @location(0) local_pos: vec2<f32>,
    @location(1) @interpolate(flat) half_extents: vec2<f32>,
    @location(2) @interpolate(flat) fill_color: vec4<f32>,
    @location(3) @interpolate(flat) stroke_color: vec4<f32>,
    @location(4) @interpolate(flat) half_stroke: f32,
};

struct LineOutput {
    @builtin(position) clip_pos: vec4<f32>,
    @location(0) v_offset: f32,
    @location(1) half_width: f32,
    @location(2) @interpolate(flat) color: vec4<f32>,
};

struct PolygonOutput {
    @builtin(position) clip_pos: vec4<f32>,
    @location(0) @interpolate(flat) color: vec4<f32>,
};

struct GradientRectOutput {
    @builtin(position) clip_pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) @interpolate(flat) start_color: vec4<f32>,
    @location(2) @interpolate(flat) end_color: vec4<f32>,
    @location(3) @interpolate(flat) vertical: f32,
    @location(4) @interpolate(flat) opacity: f32,
};

struct PathOutput {
    @builtin(position) clip_pos: vec4<f32>,
    @location(0) @interpolate(flat) color: vec4<f32>,
    @location(1) v_offset: f32,
    @location(2) half_width: f32,
    @location(3) v_len: f32,
    @location(4) @interpolate(flat) dash_start: f32,
    @location(5) @interpolate(flat) dash_len: f32,
    @location(6) @interpolate(flat) dash_offset: f32,
};

struct InstancedPathOutput {
    @builtin(position) clip_pos: vec4<f32>,
    @location(0) @interpolate(flat) color: vec4<f32>,
    @location(1) v_offset: f32,
    @location(2) half_width: f32,
};

// Signed distance functions for anti-aliased shapes.
fn sd_circle(p: vec2<f32>, r: f32) -> f32 {
    return length(p) - r;
}

fn sd_box(p: vec2<f32>, b: vec2<f32>) -> f32 {
    let d = abs(p) - b;
    return min(max(d.x, d.y), 0.0) + length(max(d, vec2<f32>(0.0)));
}

fn quad_corner(vi: u32, extent: vec2<f32>) -> vec2<f32> {
    switch vi {
        case 0u: { return vec2(-extent.x, -extent.y); }
        case 1u: { return vec2( extent.x, -extent.y); }
        case 2u: { return vec2(-extent.x,  extent.y); }
        case 3u: { return vec2( extent.x,  extent.y); }
        default: { return vec2<f32>(0.0); }
    }
}

fn to_ndc(screen_pos: vec2<f32>, scale: f32) -> vec4<f32> {
    let sw = uniforms.screen_width * scale;
    let sh = uniforms.screen_height * scale;
    return vec4((screen_pos.x / sw) * 2.0 - 1.0, 1.0 - (screen_pos.y / sh) * 2.0, 0.0, 1.0);
}

@vertex
fn circle_fill_vs(
    @builtin(vertex_index) vi: u32,
    @builtin(instance_index) ii: u32,
) -> CircleFillOutput {
    let scale = uniforms.scale_factor;
    let circle = shape_instances[ii];
    let paint = styles[circle.style];
    let radius = circle.radius * scale;
    let extent = radius + 2.0;
    let local = quad_corner(vi, vec2(extent));
    let final_pos = vec2(circle.x, circle.y) * scale + local;

    var out: CircleFillOutput;
    out.clip_pos = to_ndc(final_pos, scale);
    out.local_pos = local;
    out.fill_color = unpack4x8unorm(paint.fill);
    out.radius = radius;
    return out;
}

@fragment
fn circle_fill_fs(in: CircleFillOutput) -> @location(0) vec4<f32> {
    let dist = sd_circle(in.local_pos, in.radius);
    // The SDF is in physical pixels, so its gradient is one: the AA ramp is a
    // constant pixel wide and no screen-space derivative is needed.
    let alpha = 1.0 - smoothstep(-1.0, 1.0, dist);
    if (alpha <= 0.01) { discard; }
    return vec4(in.fill_color.rgb, in.fill_color.a * alpha);
}

@vertex
fn circle_vs(
    @builtin(vertex_index) vi: u32,
    @builtin(instance_index) ii: u32,
) -> CircleOutput {
    let scale = uniforms.scale_factor;
    let circle = shape_instances[ii];
    let paint = styles[circle.style];
    let radius = circle.radius * scale;
    let half_stroke = (paint.stroke_width * scale) * 0.5;
    let extent = radius + half_stroke + 2.0;
    let local = quad_corner(vi, vec2(extent));
    let final_pos = vec2(circle.x, circle.y) * scale + local;

    var out: CircleOutput;
    out.clip_pos = to_ndc(final_pos, scale);
    out.local_pos = local;
    out.fill_color = unpack4x8unorm(paint.fill);
    out.stroke_color = unpack4x8unorm(paint.stroke);
    out.radius = radius;
    out.half_stroke = half_stroke;
    return out;
}

@fragment
fn circle_fs(in: CircleOutput) -> @location(0) vec4<f32> {
    let dist = sd_circle(in.local_pos, in.radius);
    let aa = 1.0;

    let fill_alpha = 1.0 - smoothstep(-aa, aa, dist);
    let fill_color = vec4(in.fill_color.rgb, in.fill_color.a * fill_alpha);

    let stroke_dist = abs(dist) - in.half_stroke;
    let stroke_alpha = 1.0 - smoothstep(-aa, aa, stroke_dist);
    let stroke_color = vec4(in.stroke_color.rgb, in.stroke_color.a * stroke_alpha);

    let out_a = stroke_color.a + fill_color.a * (1.0 - stroke_color.a);
    if (out_a <= 0.01) { discard; }
    let out_rgb = (stroke_color.rgb * stroke_color.a + fill_color.rgb * fill_color.a * (1.0 - stroke_color.a)) / out_a;
    return vec4(out_rgb, out_a);
}

@vertex
fn rect_fill_vs(
    @builtin(vertex_index) vi: u32,
    @builtin(instance_index) ii: u32,
) -> RectFillOutput {
    let scale = uniforms.scale_factor;
    let r = rects[ii];
    let paint = styles[r.style];
    let half_extents = vec2(r.width, r.height) * 0.5 * scale;
    let local_pos = quad_corner(vi, half_extents + vec2<f32>(2.0));
    let center = vec2(r.x + r.width * 0.5, r.y + r.height * 0.5) * scale;
    let screen_pos = center + local_pos;

    var out: RectFillOutput;
    out.clip_pos = to_ndc(screen_pos, scale);
    out.local_pos = local_pos;
    out.half_extents = half_extents;
    out.fill_color = unpack4x8unorm(paint.fill);
    return out;
}

@fragment
fn rect_fill_fs(in: RectFillOutput) -> @location(0) vec4<f32> {
    let dist = sd_box(in.local_pos, in.half_extents);
    let alpha = 1.0 - smoothstep(-1.0, 1.0, dist);
    if (alpha <= 0.01) { discard; }
    return vec4(in.fill_color.rgb, in.fill_color.a * alpha);
}

@vertex
fn rect_vs(
    @builtin(vertex_index) vi: u32,
    @builtin(instance_index) ii: u32,
) -> RectOutput {
    let scale = uniforms.scale_factor;
    let r = rects[ii];
    let paint = styles[r.style];
    let padding = paint.stroke_width * 0.5 * scale + 2.0;
    let half_extents = vec2(r.width, r.height) * 0.5 * scale;
    let local_pos = quad_corner(vi, half_extents + vec2<f32>(padding));
    let center = vec2(r.x + r.width * 0.5, r.y + r.height * 0.5) * scale;
    let screen_pos = center + local_pos;

    var out: RectOutput;
    out.clip_pos = to_ndc(screen_pos, scale);
    out.local_pos = local_pos;
    out.half_extents = half_extents;
    out.fill_color = unpack4x8unorm(paint.fill);
    out.stroke_color = unpack4x8unorm(paint.stroke);
    out.half_stroke = paint.stroke_width * 0.5 * scale;
    return out;
}

@fragment
fn rect_fs(in: RectOutput) -> @location(0) vec4<f32> {
    let dist = sd_box(in.local_pos, in.half_extents);
    let aa = 1.0;

    let fill_alpha = 1.0 - smoothstep(-aa, aa, dist);
    let fill_color = vec4(in.fill_color.rgb, in.fill_color.a * fill_alpha);

    let stroke_dist = abs(dist) - in.half_stroke;
    let stroke_alpha = 1.0 - smoothstep(-aa, aa, stroke_dist);
    let stroke_color = vec4(in.stroke_color.rgb, in.stroke_color.a * stroke_alpha);

    let out_a = stroke_color.a + fill_color.a * (1.0 - stroke_color.a);
    if (out_a <= 0.01) { discard; }
    let out_rgb = (stroke_color.rgb * stroke_color.a + fill_color.rgb * fill_color.a * (1.0 - stroke_color.a)) / out_a;
    return vec4(out_rgb, out_a);
}

@vertex
fn line_vs(
    @builtin(vertex_index) vi: u32,
    @builtin(instance_index) ii: u32,
) -> LineOutput {
    let line = lines[ii];
    let paint = styles[line.style];
    let scale = uniforms.scale_factor;
    let p1 = vec2(line.x1, line.y1) * scale;
    let p2 = vec2(line.x2, line.y2) * scale;

    var dir = p2 - p1;
    if (length(dir) < 0.0001) {
        dir = vec2<f32>(1.0, 0.0);
    }
    dir = normalize(dir);

    let aa_padding = 1.5;
    let h_width = paint.stroke_width * 0.5 * scale;
    let total_extruding = h_width + aa_padding;
    let perp = vec2(-dir.y, dir.x) * total_extruding;

    var pos = vec2<f32>();
    var offset = 0.0;
    switch vi {
        case 0u: { pos = p1 + perp; offset =  total_extruding; }
        case 1u: { pos = p1 - perp; offset = -total_extruding; }
        case 2u: { pos = p2 + perp; offset =  total_extruding; }
        case 3u: { pos = p2 - perp; offset = -total_extruding; }
        default: { pos = p1; }
    }

    var out: LineOutput;
    out.clip_pos = to_ndc(pos, scale);
    out.v_offset = offset;
    out.half_width = h_width;
    out.color = unpack4x8unorm(paint.fill);
    return out;
}

@fragment
fn line_fs(in: LineOutput) -> @location(0) vec4<f32> {
    let dist = abs(in.v_offset) - in.half_width;
    let aa = 1.0;
    let alpha = 1.0 - smoothstep(-aa, aa, dist);
    if (alpha <= 0.01) { discard; }
    return vec4(in.color.rgb, in.color.a * alpha);
}

@vertex
fn polygon_vs(
    @location(0) position: vec2<f32>,
    @location(1) color: vec4<f32>,
    @location(2) is_fill: f32,
) -> PolygonOutput {
    let scale = uniforms.scale_factor;
    let screen_pos = position * scale;

    var out: PolygonOutput;
    out.clip_pos = to_ndc(screen_pos, scale);
    out.color = color;
    return out;
}

@fragment
fn polygon_fs(in: PolygonOutput) -> @location(0) vec4<f32> {
    return in.color;
}

// Generic filled template mesh. Vertices are the unit template; the instance
// scales and translates them, and the style supplies the colour. Any triangulated
// path run (circles keep their dedicated SDF) uses this one pipeline.
@vertex
fn mesh_vs(
    @location(0) position: vec2<f32>,
    @builtin(instance_index) ii: u32,
) -> PolygonOutput {
    let inst = shape_instances[ii];
    let paint = styles[inst.style];
    let scale = uniforms.scale_factor;
    let logical = vec2(inst.x, inst.y) + position * inst.radius;
    let screen_pos = logical * scale;

    var out: PolygonOutput;
    out.clip_pos = to_ndc(screen_pos, scale);
    out.color = unpack4x8unorm(paint.fill);
    return out;
}

@fragment
fn mesh_fs(in: PolygonOutput) -> @location(0) vec4<f32> {
    return in.color;
}

@vertex
fn grad_rect_vs(
    @builtin(vertex_index) vi: u32,
    @builtin(instance_index) ii: u32,
) -> GradientRectOutput {
    let r = gradient_rects[ii];
    var quad = vec2<f32>();
    var uv = vec2<f32>();
    switch vi {
        case 0u: { quad = vec2(r.x, r.y);                uv = vec2(0.0, 0.0); }
        case 1u: { quad = vec2(r.x + r.width, r.y);      uv = vec2(1.0, 0.0); }
        case 2u: { quad = vec2(r.x, r.y + r.height);     uv = vec2(0.0, 1.0); }
        case 3u: { quad = vec2(r.x + r.width, r.y + r.height); uv = vec2(1.0, 1.0); }
        default: { quad = vec2(r.x, r.y); }
    }

    let scale = uniforms.scale_factor;
    let screen_pos = quad * scale;

    var out: GradientRectOutput;
    out.clip_pos = to_ndc(screen_pos, scale);
    out.uv = uv;
    out.start_color = vec4(r.start_r, r.start_g, r.start_b, r.start_a);
    out.end_color = vec4(r.end_r, r.end_g, r.end_b, r.end_a);
    out.vertical = select(0.0, 1.0, r.angle > 0.0);
    out.opacity = r.opacity;
    return out;
}

@fragment
fn grad_rect_fs(in: GradientRectOutput) -> @location(0) vec4<f32> {
    var mix_val = in.uv.x;
    if (in.vertical > 0.5) {
        mix_val = in.uv.y;
    }
    let src = mix(in.start_color, in.end_color, mix_val);
    return vec4<f32>(src.rgb, src.a * in.opacity);
}

@vertex
fn path_simple_vs(
    @builtin(vertex_index) vi: u32,
    @builtin(instance_index) ii: u32,
) -> PathOutput {
    let args = path_args[ii];
    let path_style = path_styles[args.style_idx];

    let segment_idx = vi / 6u;
    let local_vertex_idx = vi % 6u;

    let p0_idx = args.start_point_idx + segment_idx;
    let p1_idx = p0_idx + 1u;

    let p0 = path_points[p0_idx];
    let p1 = path_points[p1_idx];

    if (p0.x != p0.x || p0.y != p0.y || p1.x != p1.x || p1.y != p1.y) {
        var out: PathOutput;
        out.clip_pos = vec4<f32>(0.0, 0.0, 0.0, 0.0);
        return out;
    }

    let delta = vec2<f32>(p1.x - p0.x, p1.y - p0.y);
    var current_dir = normalize(delta);
    if (length(delta) == 0.0) {
        current_dir = vec2<f32>(1.0, 0.0);
    }
    let normal = vec2<f32>(-current_dir.y, current_dir.x);
    var raw_pos = vec2<f32>(0.0, 0.0);
    var extrusion_side = 0.0;

    switch local_vertex_idx {
        case 0u: { raw_pos = vec2(p0.x, p0.y); extrusion_side =  1.0; }
        case 1u: { raw_pos = vec2(p0.x, p0.y); extrusion_side = -1.0; }
        case 2u: { raw_pos = vec2(p1.x, p1.y); extrusion_side =  1.0; }
        case 3u: { raw_pos = vec2(p1.x, p1.y); extrusion_side =  1.0; }
        case 4u: { raw_pos = vec2(p0.x, p0.y); extrusion_side = -1.0; }
        case 5u: { raw_pos = vec2(p1.x, p1.y); extrusion_side = -1.0; }
        default: {}
    }

    let v_len = select(
        p0.len,
        p1.len,
        local_vertex_idx == 2u || local_vertex_idx == 3u || local_vertex_idx == 5u,
    );

    let scale = uniforms.scale_factor;
    let actual_half_width = path_style.thickness * 0.5 * scale;
    let aa_padding = 1.5;
    let total_extruding = actual_half_width + aa_padding;
    let screen_pos = raw_pos * scale + normal * (total_extruding * extrusion_side);

    var out: PathOutput;
    out.clip_pos = to_ndc(screen_pos, scale);
    out.color = vec4<f32>(path_style.r, path_style.g, path_style.b, path_style.a);
    out.v_offset = total_extruding * extrusion_side;
    out.half_width = actual_half_width;
    out.v_len = v_len;
    out.dash_start = path_style.dash_start;
    out.dash_len = path_style.dash_len;
    out.dash_offset = path_style.dash_offset;
    return out;
}

@fragment
fn path_simple_fs(in: PathOutput) -> @location(0) vec4<f32> {
    let dist = abs(in.v_offset) - in.half_width;
    let aa = fwidth(dist) * 0.5;
    let alpha = 1.0 - smoothstep(-aa, aa, dist);
    if (alpha <= 0.01) { discard; }

    if (in.dash_len > 0.5) {
        let count = u32(in.dash_len);
        let base = u32(in.dash_start);
        var period = 0.0;
        for (var i = 0u; i < count; i = i + 1u) {
            period = period + dash_pattern[base + i];
        }
        if (period > 0.0) {
            let shifted = in.v_len + in.dash_offset;
            let t = shifted - floor(shifted / period) * period;
            var acc = 0.0;
            var visible = true;
            for (var i = 0u; i < count; i = i + 1u) {
                let segment = dash_pattern[base + i];
                if (t < acc + segment) {
                    visible = (i % 2u) == 0u;
                    break;
                }
                acc = acc + segment;
            }
            if (!visible) { discard; }
        }
    }
    return vec4<f32>(in.color.r, in.color.g, in.color.b, in.color.a * alpha);
}

// One instanced copy of a closed template boundary. The same shader draws the
// real stroke and the zero-width AA fringe along a filled shape's edge.
@vertex
fn path_instanced_vs(
    @builtin(vertex_index) vi: u32,
    @builtin(instance_index) ii: u32,
) -> InstancedPathOutput {
    let inst = shape_instances[ii];
    let paint = styles[inst.style];
    let segment_idx = vi / 6u;
    let local_vertex_idx = vi % 6u;

    let p0 = shape_path_points[paint.aux + segment_idx];
    let p1 = shape_path_points[paint.aux + segment_idx + 1u];

    let scale = uniforms.scale_factor;
    let origin = vec2<f32>(inst.x, inst.y);
    let a = (origin + vec2<f32>(p0.x, p0.y) * inst.radius) * scale;
    let b = (origin + vec2<f32>(p1.x, p1.y) * inst.radius) * scale;

    let delta = b - a;
    var dir = vec2<f32>(1.0, 0.0);
    if (length(delta) > 0.0) {
        dir = normalize(delta);
    }
    let normal = vec2<f32>(-dir.y, dir.x);

    let stroke = unpack4x8unorm(paint.stroke);
    let fill = unpack4x8unorm(paint.fill);
    var color = fill;
    var actual_half = 0.0;
    if (paint.stroke_width > 0.0 && stroke.a > 0.0) {
        color = stroke;
        actual_half = paint.stroke_width * 0.5 * scale;
    }
    let total_extruding = actual_half + 1.5;

    var raw_pos = a;
    var extrusion_side = 1.0;
    switch local_vertex_idx {
        case 0u: { raw_pos = a; extrusion_side =  1.0; }
        case 1u: { raw_pos = a; extrusion_side = -1.0; }
        case 2u: { raw_pos = b; extrusion_side =  1.0; }
        case 3u: { raw_pos = b; extrusion_side =  1.0; }
        case 4u: { raw_pos = a; extrusion_side = -1.0; }
        case 5u: { raw_pos = b; extrusion_side = -1.0; }
        default: {}
    }
    let screen_pos = raw_pos + normal * (total_extruding * extrusion_side);

    var out: InstancedPathOutput;
    out.clip_pos = to_ndc(screen_pos, scale);
    out.color = color;
    out.v_offset = total_extruding * extrusion_side;
    out.half_width = actual_half;
    return out;
}

@fragment
fn path_instanced_fs(in: InstancedPathOutput) -> @location(0) vec4<f32> {
    let dist = abs(in.v_offset) - in.half_width;
    let aa = 0.5;
    let alpha = 1.0 - smoothstep(-aa, aa, dist);
    if (alpha <= 0.01) { discard; }
    return vec4(in.color.rgb, in.color.a * alpha);
}
