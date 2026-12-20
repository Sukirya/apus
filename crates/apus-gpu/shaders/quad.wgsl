struct Quad {
    rect: vec4<f32>,
    color: vec4<f32>,
    uv: vec4<f32>,
    params: vec4<f32>,
    clip: vec4<f32>,
}

struct Push {
    viewport: vec2<f32>,
}

var<push_constant> push: Push;

@group(0) @binding(0)
var<storage, read> quads: array<Quad>;

@group(0) @binding(1)
var atlas_tex: texture_2d<f32>;

@group(0) @binding(2)
var atlas_sampler: sampler;

struct VsOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) local: vec2<f32>,
    @location(1) size: vec2<f32>,
    @location(2) color: vec4<f32>,
    @location(3) uv: vec2<f32>,
    @location(4) params: vec2<f32>,
    @location(5) logical_pos: vec2<f32>,
    @location(6) clip: vec4<f32>,
}

@vertex
fn vs_main(
    @builtin(vertex_index) vid: u32,
    @builtin(instance_index) iid: u32,
) -> VsOut {
    let q = quads[iid];

    var corner = vec2<f32>(0.0, 0.0);
    switch vid {
        case 0u: { corner = vec2<f32>(0.0, 0.0); }
        case 1u: { corner = vec2<f32>(1.0, 0.0); }
        case 2u: { corner = vec2<f32>(1.0, 1.0); }
        case 3u: { corner = vec2<f32>(0.0, 0.0); }
        case 4u: { corner = vec2<f32>(1.0, 1.0); }
        default: { corner = vec2<f32>(0.0, 1.0); }
    }

    let size = q.rect.zw;
    let local = corner * size;
    let px = q.rect.xy + local;
    let ndc = vec2<f32>(
        (px.x / push.viewport.x) * 2.0 - 1.0,
        (px.y / push.viewport.y) * 2.0 - 1.0,
    );

    var out: VsOut;
    out.pos = vec4<f32>(ndc, 0.0, 1.0);
    out.local = local;
    out.size = size;
    out.color = q.color;
    out.uv = mix(q.uv.xy, q.uv.zw, corner);
    out.params = q.params.xy;
    out.logical_pos = px;
    out.clip = q.clip;
    return out;
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    if (in.clip.z > in.clip.x || in.clip.w > in.clip.y) {
        if (
            in.logical_pos.x < in.clip.x ||
            in.logical_pos.x > in.clip.z ||
            in.logical_pos.y < in.clip.y ||
            in.logical_pos.y > in.clip.w
        ) {
            discard;
        }
    }

    if (in.params.y > 0.5) {
        let mask = textureSample(atlas_tex, atlas_sampler, in.uv).r;
        let alpha = in.color.a * mask;
        if (alpha <= 0.001) {
            discard;
        }
        return vec4<f32>(in.color.rgb, alpha);
    }

    let half_size = in.size * 0.5;
    let r = clamp(in.params.x, 0.0, min(half_size.x, half_size.y));
    let p = in.local - half_size;
    let q = abs(p) - (half_size - vec2<f32>(r, r));
    let dist = length(max(q, vec2<f32>(0.0, 0.0))) + min(max(q.x, q.y), 0.0) - r;
    let coverage = clamp(0.5 - dist, 0.0, 1.0);
    let alpha = in.color.a * coverage;
    if (alpha <= 0.001) {
        discard;
    }
    return vec4<f32>(in.color.rgb, alpha);
}
