// WebGPU & WebGL2-safe interactive WGSL shaders with live pan/zoom camera + S4 effects.

struct CameraUniform {
    resolution: vec2<f32>,
    pan: vec2<f32>,
    zoom: f32,
    _pad0: f32,
    _pad1: vec2<f32>,
};

@group(0) @binding(0)
var<uniform> u_cam: CameraUniform;

struct VertexIn {
    @location(0) pos: vec2<f32>,
    @location(1) color: vec4<f32>,
};

struct VertexOut {
    @builtin(position) clip_pos: vec4<f32>,
    @location(0) color: vec4<f32>,
};

@vertex
fn vs_geom(v: VertexIn) -> VertexOut {
    var out: VertexOut;
    let screen = (v.pos * u_cam.zoom) + u_cam.pan;
    let ndc_x = (screen.x / u_cam.resolution.x) * 2.0 - 1.0;
    let ndc_y = 1.0 - (screen.y / u_cam.resolution.y) * 2.0;
    out.clip_pos = vec4<f32>(ndc_x, ndc_y, 0.0, 1.0);
    out.color = v.color;
    return out;
}

@fragment
fn fs_geom(in: VertexOut) -> @location(0) vec4<f32> {
    return in.color;
}

struct EffectUniform {
    rect: vec4<f32>,
    resolution: vec2<f32>,
    pan: vec2<f32>,
    zoom: f32,
    param0: f32,
    param1: f32,
    kind: u32,
};

@group(0) @binding(0)
var<uniform> u_fx: EffectUniform;

@group(0) @binding(1)
var u_src_tex: texture_2d<f32>;

@group(0) @binding(2)
var u_src_samp: sampler;

struct FullscreenOut {
    @builtin(position) clip_pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@vertex
fn vs_effect(@builtin(vertex_index) vid: u32) -> FullscreenOut {
    var corners = array<vec2<f32>, 6>(
        vec2<f32>(0.0, 0.0),
        vec2<f32>(1.0, 0.0),
        vec2<f32>(1.0, 1.0),
        vec2<f32>(0.0, 0.0),
        vec2<f32>(1.0, 1.0),
        vec2<f32>(0.0, 1.0),
    );
    let c = corners[vid];
    let world_px = u_fx.rect.xy + c * u_fx.rect.zw;
    let screen = world_px * u_fx.zoom + u_fx.pan;
    let ndc = vec2<f32>(
        (screen.x / u_fx.resolution.x) * 2.0 - 1.0,
        1.0 - (screen.y / u_fx.resolution.y) * 2.0,
    );
    var out: FullscreenOut;
    out.clip_pos = vec4<f32>(ndc, 0.0, 1.0);
    out.uv = c;
    return out;
}

fn hash21(p: vec2<f32>) -> f32 {
    let h = dot(p, vec2<f32>(127.1, 311.7));
    return fract(sin(h) * 43758.5453123);
}

fn rounded_box_sdf(p: vec2<f32>, half_size: vec2<f32>, radius: f32) -> f32 {
    let q = abs(p) - half_size + vec2<f32>(radius);
    return length(max(q, vec2<f32>(0.0))) + min(max(q.x, q.y), 0.0) - radius;
}

fn sample_blur(screen_uv: vec2<f32>, radius_px: f32) -> vec4<f32> {
    let texel = vec2<f32>(1.0) / u_fx.resolution;
    var acc = textureSampleLevel(u_src_tex, u_src_samp, screen_uv, 0.0) * 0.20;
    let offsets = array<vec2<f32>, 8>(
        vec2<f32>( 1.0,  0.0),
        vec2<f32>(-1.0,  0.0),
        vec2<f32>( 0.0,  1.0),
        vec2<f32>( 0.0, -1.0),
        vec2<f32>( 0.707,  0.707),
        vec2<f32>(-0.707,  0.707),
        vec2<f32>( 0.707, -0.707),
        vec2<f32>(-0.707, -0.707),
    );
    for (var i = 0; i < 8; i = i + 1) {
        acc += textureSampleLevel(u_src_tex, u_src_samp, screen_uv + offsets[i] * texel * radius_px, 0.0) * 0.10;
    }
    return acc;
}

@fragment
fn fs_effect(in: FullscreenOut) -> @location(0) vec4<f32> {
    let screen_px = (u_fx.rect.xy + in.uv * u_fx.rect.zw) * u_fx.zoom + u_fx.pan;
    let screen_uv = clamp(screen_px / u_fx.resolution, vec2<f32>(0.0), vec2<f32>(1.0));
    let local_p = (in.uv - vec2<f32>(0.5)) * u_fx.rect.zw;
    let half_sz = u_fx.rect.zw * 0.5;
    let sdf = rounded_box_sdf(local_p, half_sz, min(28.0, min(half_sz.x, half_sz.y)));
    let mask = 1.0 - smoothstep(-1.0, 1.0, sdf);
    if (mask <= 0.001) {
        discard;
    }

    if (u_fx.kind == 0u) {
        let radius = mix(u_fx.param0, u_fx.param1, clamp(in.uv.y, 0.0, 1.0)) * u_fx.zoom;
        let col = sample_blur(screen_uv, radius);
        return vec4<f32>(col.rgb, mask);
    } else if (u_fx.kind == 1u) {
        let edge_band = smoothstep(-u_fx.param0 * 2.0, 0.0, sdf);
        let normal = normalize(local_p + vec2<f32>(0.0001));
        let refract_uv = clamp(screen_uv - normal * (edge_band * u_fx.param0 * u_fx.zoom / u_fx.resolution), vec2<f32>(0.0), vec2<f32>(1.0));
        let chroma = (edge_band * 2.5 * u_fx.zoom) / u_fx.resolution;
        let r = sample_blur(refract_uv + vec2<f32>(chroma.x, 0.0), u_fx.param1 * 12.0 * u_fx.zoom).r;
        let g = sample_blur(refract_uv, u_fx.param1 * 12.0 * u_fx.zoom).g;
        let b = sample_blur(refract_uv - vec2<f32>(chroma.x, 0.0), u_fx.param1 * 12.0 * u_fx.zoom).b;
        let rim = pow(clamp(1.0 + sdf / 10.0, 0.0, 1.0), 3.0) * 0.45;
        let spec = max(dot(normal, normalize(vec2<f32>(-0.6, -0.8))), 0.0) * rim;
        let rgb = vec3<f32>(r, g, b) * 0.92 + vec3<f32>(0.08, 0.10, 0.14) + vec3<f32>(spec);
        return vec4<f32>(rgb, mask * 0.94);
    } else {
        let base = textureSampleLevel(u_src_tex, u_src_samp, screen_uv, 0.0);
        let grain = (hash21(floor((u_fx.rect.xy + in.uv * u_fx.rect.zw) / max(u_fx.param0, 0.5))) - 0.5) * u_fx.param1 * 0.65;
        return vec4<f32>(clamp(base.rgb + vec3<f32>(grain), vec3<f32>(0.0), vec3<f32>(1.0)), mask);
    }
}
