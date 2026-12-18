// Draws shapes and lines on the GPU.
// Group 0 holds the shared screen settings; group 1 holds the shapes.

struct Uniforms {
    screen_width: f32,
    screen_height: f32,
    scale_factor: f32,
    _padding: f32, // Preserves strict 16-byte alignment for std140 layout
};

@group(0) @binding(0) var<uniform> uniforms: Uniforms;


// ============================================================================
// SECTION 2: INSTANCE DATA STRUCTURES & ISOLATED BINDINGS (GROUP 1)
// ============================================================================

// ----------------------------------------------------------------------------
// 2.1 Circle Data & Binding
// ----------------------------------------------------------------------------
struct PointData {
    x: f32,
    y: f32,
    fill_r: f32,
    fill_g: f32,
    fill_b: f32,
    fill_a: f32,
    stroke_r: f32,
    stroke_g: f32,
    stroke_b: f32,
    stroke_a: f32,
    radius: f32,
    stroke_width: f32,
};
@group(1) @binding(0) var<storage, read> circles: array<PointData>;

// ----------------------------------------------------------------------------
// 2.2 Rectangle Data & Binding
// ----------------------------------------------------------------------------
struct RectData {
    x: f32,
    y: f32,
    width: f32,
    height: f32,
    fill_r: f32,
    fill_g: f32,
    fill_b: f32,
    fill_a: f32,
    stroke_r: f32,
    stroke_g: f32,
    stroke_b: f32,
    stroke_a: f32,
    stroke_width: f32,
    corner_radius: f32,
};
@group(1) @binding(0) var<storage, read> rects: array<RectData>;

// ----------------------------------------------------------------------------
// 2.3 Line Data & Binding
// ----------------------------------------------------------------------------
struct LineData {
    x1: f32,
    y1: f32,
    x2: f32,
    y2: f32,
    r: f32,
    g: f32,
    b: f32,
    a: f32,
    width: f32,
    _pad1: f32, // Padding fields to guarantee 16-byte structural boundaries
    _pad2: f32,
    _pad3: f32,
};
@group(1) @binding(0) var<storage, read> lines: array<LineData>;

// ----------------------------------------------------------------------------
// 2.4 Gradient Rectangle Data & Binding
// ----------------------------------------------------------------------------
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
@group(1) @binding(0) var<storage, read> gradient_rects: array<GradientRectData>;

// ----------------------------------------------------------------------------
// 2.5 Polyline Path Extrusion Data & Binding
// Note: Requires 3 distinct storage slots to handle decoupled streaming queues
// ----------------------------------------------------------------------------
struct PathPointData {
    x: f32,
    y: f32,
    // Cumulative arc length from the path start. The dashed stroke measures
    // the dash pattern against this, so dashes stay even across segments.
    len: f32,
};

struct PathStyle {
    r: f32,
    g: f32,
    b: f32,
    a: f32,
    thickness: f32,
    // Slice of `dash_pattern` for this path; dash_len == 0 is a solid stroke.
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

@group(1) @binding(0) var<storage, read> path_points: array<PathPointData>;
@group(1) @binding(1) var<storage, read> path_styles: array<PathStyle>;
@group(1) @binding(2) var<storage, read> path_args: array<PathArgs>;
@group(1) @binding(3) var<storage, read> dash_pattern: array<f32>;


// ============================================================================
// SECTION 3: VERTEX OUTPUT PIPELINE STRUCTURES
// ============================================================================

struct CircleOutput {
    @builtin(position) clip_pos: vec4<f32>,
    @location(0) local_pos: vec2<f32>,
    @location(1) @interpolate(flat) fill_color: vec4<f32>,
    @location(2) @interpolate(flat) stroke_color: vec4<f32>,
    @location(3) @interpolate(flat) radius: f32,
    @location(4) @interpolate(flat) half_stroke: f32,
};

struct RectOutput {
    @builtin(position) clip_pos: vec4<f32>,
    @location(0) local_pos: vec2<f32>,
    @location(1) @interpolate(flat) half_extents: vec2<f32>,
    @location(2) @interpolate(flat) fill_color: vec4<f32>,
    @location(3) @interpolate(flat) stroke_color: vec4<f32>,
    @location(4) @interpolate(flat) corner_radius: f32,
    @location(5) @interpolate(flat) half_stroke: f32,
};

struct LineOutput {
    @builtin(position) clip_pos: vec4<f32>,
    @location(0) v_offset: f32,    // Signed distance from the central axis for AA profiling
    @location(1) half_width: f32,  // Hard boundary limit for the line thickness
    @location(2) @interpolate(flat) color: vec4<f32>,
};

struct PolygonOutput {
    @builtin(position) clip_pos: vec4<f32>,
    @location(0) color: vec4<f32>,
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
    // Arc length at this vertex, interpolated along the segment.
    @location(3) v_len: f32,
    @location(4) @interpolate(flat) dash_start: f32,
    @location(5) @interpolate(flat) dash_len: f32,
    @location(6) @interpolate(flat) dash_offset: f32,
};


// ============================================================================
// SECTION 4: SIGNED DISTANCE FIELD (SDF) CORE MATH LIBRARY
// ============================================================================

/// Computes the Signed Distance Field for a perfect circle.
fn sd_circle(p: vec2<f32>, r: f32) -> f32 {
    return length(p) - r;
}

/// Computes the Signed Distance Field for a rectangle with optional rounded corners.
fn sd_rounded_rect(p: vec2<f32>, b: vec2<f32>, r: f32) -> f32 {
    let d = abs(p) - b + vec2(r);
    return min(max(d.x, d.y), 0.0) + length(max(d, vec2(0.0))) - r;
}


// ============================================================================
// SECTION 5: SHADER PIPELINES (VERTEX & FRAGMENT)
// ============================================================================

// ----------------------------------------------------------------------------
// 5.1 Circle Pipeline
// ----------------------------------------------------------------------------
@vertex
fn circle_vs(@builtin(vertex_index) vi: u32, @builtin(instance_index) ii: u32) -> CircleOutput {
    var quad = vec2<f32>();
    switch vi {
        case 0u: { quad = vec2(-1.0, -1.0); }
        case 1u: { quad = vec2(1.0, -1.0); }
        case 2u: { quad = vec2(-1.0, 1.0); }
        case 3u: { quad = vec2(1.0, 1.0); }
        default: { quad = vec2(0.0); }
    }

    let scale = uniforms.scale_factor;
    let circle = circles[ii];
    let radius = circle.radius * scale;
    let half_stroke = (circle.stroke_width * scale) * 0.5;

    // Inflate the quad only by the stroke's outer half plus a small screen-
    // space margin for the SDF anti-aliasing fade.
    let extent = radius + half_stroke + 2.0;
    let local = quad * extent;
    let final_pos = vec2(circle.x, circle.y) * scale + local;

    let sw = uniforms.screen_width * scale;
    let sh = uniforms.screen_height * scale;
    let ndc = vec4((final_pos.x/sw)*2.0-1.0, 1.0-(final_pos.y/sh)*2.0, 0.0, 1.0);

    var out: CircleOutput;
    out.clip_pos = ndc;
    out.local_pos = local;
    out.fill_color = vec4(circle.fill_r, circle.fill_g, circle.fill_b, circle.fill_a);
    out.stroke_color = vec4(circle.stroke_r, circle.stroke_g, circle.stroke_b, circle.stroke_a);
    out.radius = radius;
    out.half_stroke = half_stroke;
    return out;
}

@fragment
fn circle_fs(in: CircleOutput) -> @location(0) vec4<f32> {
    let dist = sd_circle(in.local_pos, in.radius);
    let aa = fwidth(dist);

    // Compute Core Fill
    let fill_alpha = 1.0 - smoothstep(-aa, aa, dist);
    let fill_color = vec4(in.fill_color.rgb, in.fill_color.a * fill_alpha);

    // Compute Boundary Stroke (Centered)
    let stroke_dist = abs(dist) - in.half_stroke;
    let stroke_alpha = 1.0 - smoothstep(-aa, aa, stroke_dist);
    let stroke_color = vec4(in.stroke_color.rgb, in.stroke_color.a * stroke_alpha);

    // Standard Porter-Duff Over Alpha Compositing
    let out_a = stroke_color.a + fill_color.a * (1.0 - stroke_color.a);
    if (out_a <= 0.01) { discard; }

    let out_rgb = (stroke_color.rgb * stroke_color.a + fill_color.rgb * fill_color.a * (1.0 - stroke_color.a)) / out_a;
    return vec4(out_rgb, out_a);
}

// ----------------------------------------------------------------------------
// 5.2 Rectangle Pipeline
// ----------------------------------------------------------------------------
@vertex
fn rect_vs(@builtin(vertex_index) vi: u32, @builtin(instance_index) ii: u32) -> RectOutput {
    let r = rects[ii];
    let scale = uniforms.scale_factor;

    // Dynamic quad inflation to prevent clipping of the external stroke
    // perimeter plus a small margin for the anti-aliasing fade.
    let padding = (r.stroke_width * 0.5 + 2.0) * scale;
    let half_extents = vec2(r.width, r.height) * 0.5 * scale;
    let extents = half_extents + vec2(padding);

    var local_pos = vec2<f32>();
    switch vi {
        case 0u: { local_pos = vec2(-extents.x, -extents.y); }
        case 1u: { local_pos = vec2( extents.x, -extents.y); }
        case 2u: { local_pos = vec2(-extents.x,  extents.y); }
        case 3u: { local_pos = vec2( extents.x,  extents.y); }
        default: { local_pos = vec2(0.0); }
    }

    let center = vec2(r.x + r.width * 0.5, r.y + r.height * 0.5) * scale;
    let screen_pos = center + local_pos;

    let sw = uniforms.screen_width * scale;
    let sh = uniforms.screen_height * scale;
    let ndc = vec4((screen_pos.x / sw) * 2.0 - 1.0, 1.0 - (screen_pos.y / sh) * 2.0, 0.0, 1.0);

    var out: RectOutput;
    out.clip_pos = ndc;
    out.local_pos = local_pos;
    out.half_extents = half_extents;
    out.fill_color = vec4(r.fill_r, r.fill_g, r.fill_b, r.fill_a);
    out.stroke_color = vec4(r.stroke_r, r.stroke_g, r.stroke_b, r.stroke_a);
    out.corner_radius = r.corner_radius * scale;
    out.half_stroke = (r.stroke_width * scale) * 0.5;
    return out;
}

@fragment
fn rect_fs(in: RectOutput) -> @location(0) vec4<f32> {
    let dist = sd_rounded_rect(in.local_pos, in.half_extents, in.corner_radius);
    let aa = fwidth(dist);

    // Compute Core Fill
    let fill_alpha = 1.0 - smoothstep(-aa, aa, dist);
    let fill_color = vec4(in.fill_color.rgb, in.fill_color.a * fill_alpha);

    // Compute Boundary Stroke (Centered)
    let stroke_dist = abs(dist) - in.half_stroke;
    let stroke_alpha = 1.0 - smoothstep(-aa, aa, stroke_dist);
    let stroke_color = vec4(in.stroke_color.rgb, in.stroke_color.a * stroke_alpha);

    // Alpha Compositing
    let out_a = stroke_color.a + fill_color.a * (1.0 - stroke_color.a);
    if (out_a <= 0.01) { discard; }

    let out_rgb = (stroke_color.rgb * stroke_color.a + fill_color.rgb * fill_color.a * (1.0 - stroke_color.a)) / out_a;
    return vec4(out_rgb, out_a);
}

// ----------------------------------------------------------------------------
// 5.3 Line Segment Pipeline
// ----------------------------------------------------------------------------
@vertex
fn line_vs(@builtin(vertex_index) vi: u32, @builtin(instance_index) ii: u32) -> LineOutput {
    let line = lines[ii];
    let scale = uniforms.scale_factor;
    let p1 = vec2(line.x1, line.y1) * scale;
    let p2 = vec2(line.x2, line.y2) * scale;
    
    var dir = p2 - p1;
    if (length(dir) < 0.0001) {
        dir = vec2<f32>(1.0, 0.0);
    }
    dir = normalize(dir);
    
    // Extrude geometry to create sub-pixel feathering margins
    let aa_padding = 1.5; 
    let h_width = line.width * 0.5 * scale;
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

    let sw = uniforms.screen_width * scale;
    let sh = uniforms.screen_height * scale;
    let ndc = vec4((pos.x / sw) * 2.0 - 1.0, 1.0 - (pos.y / sh) * 2.0, 0.0, 1.0);

    var out: LineOutput;
    out.clip_pos = ndc;
    out.v_offset = offset;
    out.half_width = h_width;
    out.color = vec4(line.r, line.g, line.b, line.a);
    return out;
}

@fragment
fn line_fs(in: LineOutput) -> @location(0) vec4<f32> {
    // Formulate analytical edge distance
    let dist = abs(in.v_offset) - in.half_width;
    let aa = fwidth(dist);
    let alpha = 1.0 - smoothstep(-aa, aa, dist);

    if (alpha <= 0.01) { discard; }

    return vec4(in.color.rgb, in.color.a * alpha);
}

// ----------------------------------------------------------------------------
// 5.4 Polygon Pipeline (Triangle/Star/Diamond via Vertex Buffer)
// ----------------------------------------------------------------------------
@vertex
fn polygon_vs(
    @location(0) position: vec2<f32>,
    @location(1) color: vec4<f32>,
    @location(2) is_fill: f32
) -> PolygonOutput {
    let scale = uniforms.scale_factor;
    let screen_pos = position * scale;
    let sw = uniforms.screen_width * scale;
    let sh = uniforms.screen_height * scale;
    let ndc = vec4((screen_pos.x/sw)*2.0-1.0, 1.0-(screen_pos.y/sh)*2.0, 0.0, 1.0);

    var out: PolygonOutput;
    out.clip_pos = ndc;
    out.color = color;
    return out;
}

@fragment
fn polygon_fs(in: PolygonOutput) -> @location(0) vec4<f32> {
    return in.color;
}

// ----------------------------------------------------------------------------
// 5.5 Gradient Rectangle Pipeline
// ----------------------------------------------------------------------------
@vertex
fn grad_rect_vs(@builtin(vertex_index) vi: u32, @builtin(instance_index) ii: u32) -> GradientRectOutput {
    let r = gradient_rects[ii];
    var quad = vec2<f32>();
    var uv = vec2<f32>();
    
    // UV Mapping: Top=0.0 to Bottom=1.0, Left=0.0 to Right=1.0
    switch vi {
        case 0u: { quad = vec2(r.x, r.y);                uv = vec2(0.0, 0.0); }
        case 1u: { quad = vec2(r.x + r.width, r.y);      uv = vec2(1.0, 0.0); }
        case 2u: { quad = vec2(r.x, r.y + r.height);     uv = vec2(0.0, 1.0); }
        case 3u: { quad = vec2(r.x + r.width, r.y + r.height); uv = vec2(1.0, 1.0); }
        default: { quad = vec2(r.x, r.y); }
    }

    let scale = uniforms.scale_factor;
    let screen_pos = quad * scale;
    let sw = uniforms.screen_width * scale;
    let sh = uniforms.screen_height * scale;
    let ndc = vec4((screen_pos.x / sw) * 2.0 - 1.0, 1.0 - (screen_pos.y / sh) * 2.0, 0.0, 1.0);

    var out: GradientRectOutput;
    out.clip_pos = ndc;
    out.uv = uv;
    out.start_color = vec4(r.start_r, r.start_g, r.start_b, r.start_a);
    out.end_color = vec4(r.end_r, r.end_g, r.end_b, r.end_a);
    out.vertical = select(0.0, 1.0, r.angle > 0.0);
    out.opacity = r.opacity;
    return out;
}

@fragment
fn grad_rect_fs(in: GradientRectOutput) -> @location(0) vec4<f32> {
    // Resolve interpolation axis based on CPU-provided angle parameter
    var mix_val = in.uv.x;
    if (in.vertical > 0.5) {
        mix_val = in.uv.y;
    }

    let src = mix(in.start_color, in.end_color, mix_val);
    // Straight-alpha output; the pipeline's alpha blending premultiplies it.
    return vec4<f32>(src.rgb, src.a * in.opacity);
}

// ----------------------------------------------------------------------------
// 5.6 Pure GPU Polyline Extrusion Pipeline
// ----------------------------------------------------------------------------
@vertex
fn path_simple_vs(
    @builtin(vertex_index) vi: u32,
    @builtin(instance_index) ii: u32 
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

    // Arc length at this vertex; interpolates linearly along the segment.
    let v_len = select(
        p0.len,
        p1.len,
        local_vertex_idx == 2u || local_vertex_idx == 3u || local_vertex_idx == 5u,
    );

    let scale = uniforms.scale_factor;
    
    // Screen-space over-extrusion for anti-aliasing
    let actual_half_width = path_style.thickness * 0.5 * scale;
    let aa_padding = 1.5; // Extra 1.5 pixels extrusion as fade buffer for anti-aliasing
    let total_extruding = actual_half_width + aa_padding;

    // Separate base coordinate and extrusion vector to ensure accurate line thickness in screen pixel space
    let screen_pos_base = raw_pos * scale;
    let screen_offset = normal * (total_extruding * extrusion_side);
    let screen_pos = screen_pos_base + screen_offset;

    let sw = uniforms.screen_width * scale;
    let sh = uniforms.screen_height * scale;
    let ndc_x = (screen_pos.x / sw) * 2.0 - 1.0;
    let ndc_y = 1.0 - (screen_pos.y / sh) * 2.0;

    var out: PathOutput;
    out.clip_pos = vec4<f32>(ndc_x, ndc_y, 0.0, 1.0);
    out.color = vec4<f32>(path_style.r, path_style.g, path_style.b, path_style.a);
    // Pass offset and actual target width to fragment shader for SDF clipping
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
    // Calculate distance from current pixel to the logical edge of the line segment
    let dist = abs(in.v_offset) - in.half_width;
    
    // Create a precise 0.5 pixel physical anti-aliasing fade
    let aa = fwidth(dist) * 0.5; 
    let alpha = 1.0 - smoothstep(-aa, aa, dist);
    
    // Discard fully transparent redundant pixels
    if (alpha <= 0.01) { discard; }

    // Dashed stroke: walk the dash pattern and drop the pixels that land in a
    // gap. The pattern alternates dash/gap and repeats every `period`.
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
