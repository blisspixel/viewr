// Draws one image as a generated quad. Opaque images use an sRGB texture, so
// sampling linearizes on read and the sRGB surface re-encodes on write.
// A texture with any alpha below 255 is already premultiplied linear
// (RGBA16F when supported within budget, else RGBA8); that sample is
// returned unchanged and blended over the background.
// The checkerboard entry point paints screen-space cells under the same quad.

struct Placement {
    // xy: half-extent as a fraction of the viewport. zw: center offset in NDC.
    scale_offset: vec4<f32>,
    // 2x2 matrix for UV transformations (rotation and flipping).
    uv_matrix: vec4<f32>,
    // x0, y0, x1, y1 in UV space.
    crop_rect: vec4<f32>,
    // x: clipping zebras, y: focus peaking, z: peaking threshold, w: straighten radians.
    inspect_params: vec4<f32>,
};

struct CheckerParams {
    color_a: vec4<f32>,
    color_b: vec4<f32>,
    cell_px: f32,
    _pad0: f32,
    _pad1: f32,
    _pad2: f32,
};

@group(0) @binding(0) var<uniform> place: Placement;
@group(0) @binding(1) var image_tex: texture_2d<f32>;
@group(0) @binding(2) var image_sampler: sampler;
@group(1) @binding(0) var<uniform> checker: CheckerParams;

struct VsOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@vertex
fn vs_main(@builtin(vertex_index) index: u32) -> VsOut {
    // Two triangles covering a unit quad, corners in [-1, 1].
    var corners = array<vec2<f32>, 4>(
        vec2<f32>(-1.0, -1.0),
        vec2<f32>( 1.0, -1.0),
        vec2<f32>(-1.0,  1.0),
        vec2<f32>( 1.0,  1.0),
    );
    var order = array<u32, 6>(0u, 1u, 2u, 2u, 1u, 3u);

    let corner = corners[order[index]];
    let scale = place.scale_offset.xy;
    let offset = place.scale_offset.zw;

    var out: VsOut;
    out.clip = vec4<f32>(corner * scale + offset, 0.0, 1.0);

    // Map clip-space corner to texture space, flipping y so the image is upright.
    let base_uv = vec2<f32>((corner.x + 1.0) * 0.5, (1.0 - corner.y) * 0.5);
    let centered = base_uv - vec2<f32>(0.5, 0.5);

    let m = mat2x2<f32>(place.uv_matrix.xy, place.uv_matrix.zw);
    out.uv = m * centered + vec2<f32>(0.5, 0.5);

    return out;
}

fn perceptual_luma(c: vec4<f32>) -> f32 {
    let straight = select(c.rgb, c.rgb / max(c.a, 0.0001), c.a < 0.999);
    let y = dot(max(straight, vec3<f32>(0.0)), vec3<f32>(0.2126, 0.7152, 0.0722));
    return sqrt(y);
}

fn sample_peaking_luma(uv: vec2<f32>) -> f32 {
    let clamped = clamp(uv, vec2<f32>(0.0), vec2<f32>(1.0));
    return perceptual_luma(textureSampleLevel(image_tex, image_sampler, clamped, 0.0));
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    let angle = place.inspect_params.w;
    var sample_uv = in.uv;
    if (abs(angle) > 0.0001) {
        let dims = max(vec2<f32>(textureDimensions(image_tex, 0)), vec2<f32>(1.0, 1.0));
        let delta = (in.uv - vec2<f32>(0.5, 0.5)) * dims;
        let c = cos(angle);
        let s = sin(angle);
        let rotated = vec2<f32>(delta.x * c + delta.y * s, -delta.x * s + delta.y * c);
        sample_uv = rotated / dims + vec2<f32>(0.5, 0.5);
    }
    let in_bounds = sample_uv.x >= 0.0 && sample_uv.x <= 1.0 && sample_uv.y >= 0.0 && sample_uv.y <= 1.0;
    var color = textureSample(
        image_tex,
        image_sampler,
        clamp(sample_uv, vec2<f32>(0.0), vec2<f32>(1.0)),
    );
    if (!in_bounds) {
        discard;
    }
    let visible = color.a > 0.01;
    let premul = color.a < 0.999;

    if (visible && (place.inspect_params.x > 0.5 || place.inspect_params.y > 0.5)) {
        var rgb = select(color.rgb, color.rgb / max(color.a, 0.0001), premul);

        if (place.inspect_params.y > 0.5) {
            let texel = 1.0 / max(vec2<f32>(textureDimensions(image_tex, 0)), vec2<f32>(1.0, 1.0));
            let tl = sample_peaking_luma(sample_uv + vec2<f32>(-texel.x, -texel.y));
            let t = sample_peaking_luma(sample_uv + vec2<f32>(0.0, -texel.y));
            let tr = sample_peaking_luma(sample_uv + vec2<f32>(texel.x, -texel.y));
            let l = sample_peaking_luma(sample_uv + vec2<f32>(-texel.x, 0.0));
            let r = sample_peaking_luma(sample_uv + vec2<f32>(texel.x, 0.0));
            let bl = sample_peaking_luma(sample_uv + vec2<f32>(-texel.x, texel.y));
            let b = sample_peaking_luma(sample_uv + vec2<f32>(0.0, texel.y));
            let br = sample_peaking_luma(sample_uv + vec2<f32>(texel.x, texel.y));

            let gx = (-tl - 2.0 * l - bl) + (tr + 2.0 * r + br);
            let gy = (-tl - 2.0 * t - tr) + (bl + 2.0 * b + br);
            let grad = sqrt(gx * gx + gy * gy) * 0.25;
            let thresh = max(place.inspect_params.z, 0.05);
            if (grad > thresh) {
                let weight = clamp((grad - thresh) / (thresh * 1.5), 0.35, 0.85);
                rgb = mix(rgb, vec3<f32>(0.04, 0.92, 0.14), weight);
            }
        }

        if (place.inspect_params.x > 0.5) {
            let stripe = ((i32(in.clip.x) + i32(in.clip.y)) & 7) < 3;
            let max_c = max(rgb.r, max(rgb.g, rgb.b));
            let min_c = min(rgb.r, min(rgb.g, rgb.b));
            if (stripe && max_c >= 0.991) {
                rgb = vec3<f32>(0.90, 0.04, 0.04);
            } else if (stripe && min_c <= 0.00031) {
                rgb = vec3<f32>(0.02, 0.35, 0.95);
            }
        }

        color = vec4<f32>(select(rgb, rgb * color.a, premul), color.a);
    }

    if (place.crop_rect.z > place.crop_rect.x) {
        if (in.uv.x < place.crop_rect.x || in.uv.x > place.crop_rect.z ||
            in.uv.y < place.crop_rect.y || in.uv.y > place.crop_rect.w) {
            // ~50% dim outside the live crop (DESIGN: mode must be obvious).
            color = vec4<f32>(color.rgb * 0.45, color.a);
        }
    }
    return color;
}

@fragment
fn fs_checker(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    // Framebuffer pixels, not image UVs, so pan and zoom do not move the cells.
    let cell = max(checker.cell_px, 1.0);
    let x = i32(floor(pos.x / cell));
    let y = i32(floor(pos.y / cell));
    if ((x + y) & 1) == 0 {
        return checker.color_a;
    }
    return checker.color_b;
}
