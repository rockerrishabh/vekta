// WebGL2-compatible WGSL shaders for Vekta Phase 0 GPU Spike (no compute shaders).
// Covers:
// 1. Solid/color tessellated geometry pass (lyon)
// 2. Real Figma S4 effects passes:
//    - Progressive Blur (directional radial/linear radius ramp)
//    - Glass / Refraction (screen-space distortion, chromatic offset, frost, specular rim)
//    - Procedural Noise / Texture (hash grain overlay)

struct SceneUniform {
    resolution: vec2<f32>,
    _pad: vec2<f32>,
};

@group(0) @binding(0)
var<uniform> u_scene: SceneUniform;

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
    let ndc_x = (v.pos.x / u_scene.resolution.x) * 2.0 - 1.0;
    let ndc_y = 1.0 - (v.pos.y / u_scene.resolution.y) * 2.0;
    out.clip_pos = vec4<f32>(ndc_x, ndc_y, 0.0, 1.0);
    out.color = v.color;
    return out;
}

@fragment
fn fs_geom(in: VertexOut) -> @location(0) vec4<f32> {
    return in.color;
}

// ---------- Fullscreen Effects Pass (S4 Figma Parity Proof) ----------

struct EffectUniform {
    rect: vec4<f32>,        // x, y, w, h in pixels
    resolution: vec2<f32>,  // canvas width, height
    param0: f32,            // start_radius / depth / scale
    param1: f32,            // end_radius / frost / density
    kind: u32,              // 0 = ProgressiveBlur, 1 = GlassRefraction, 2 = NoiseTexture
    _pad0: u32,
    _pad1: u32,
    _pad2: u32,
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
    // Emit quad covering u_fx.rect in pixel coordinates
    var corners = array<vec2<f32>, 6>(
        vec2<f32>(0.0, 0.0),
        vec2<f32>(1.0, 0.0),
        vec2<f32>(1.0, 1.0),
        vec2<f32>(0.0, 0.0),
        vec2<f32>(1.0, 1.0),
        vec2<f32>(0.0, 1.0),
    );
    let c = corners[vid];
    let px = u_fx.rect.xy + c * u_fx.rect.zw;
    let ndc = vec2<f32>(
        (px.x / u_fx.resolution.x) * 2.0 - 1.0,
        1.0 - (px.y / u_fx.resolution.y) * 2.0,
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
    let px = u_fx.rect.xy + in.uv * u_fx.rect.zw;
    let screen_uv = px / u_fx.resolution;
    let local_p = (in.uv - vec2<f32>(0.5)) * u_fx.rect.zw;
    let half_sz = u_fx.rect.zw * 0.5;
    let sdf = rounded_box_sdf(local_p, half_sz, min(28.0, min(half_sz.x, half_sz.y)));
    let mask = 1.0 - smoothstep(-1.0, 1.0, sdf);
    if (mask <= 0.001) {
        discard;
    }

    if (u_fx.kind == 0u) {
        // Progressive Blur: ramp blur radius top -> bottom across the node
        let radius = mix(u_fx.param0, u_fx.param1, clamp(in.uv.y, 0.0, 1.0));
        let col = sample_blur(screen_uv, radius);
        return vec4<f32>(col.rgb, mask);
    } else if (u_fx.kind == 1u) {
        // Glass / Refraction: edge normal distortion, chromatic split, frost & Fresnel specular rim
        let edge_band = smoothstep(-u_fx.param0 * 2.0, 0.0, sdf);
        let normal = normalize(local_p + vec2<f32>(0.0001));
        let refract_uv = screen_uv - normal * (edge_band * u_fx.param0 / u_fx.resolution);
        let chroma = (edge_band * 2.5) / u_fx.resolution;
        let r = sample_blur(refract_uv + vec2<f32>(chroma.x, 0.0), u_fx.param1 * 12.0).r;
        let g = sample_blur(refract_uv, u_fx.param1 * 12.0).g;
        let b = sample_blur(refract_uv - vec2<f32>(chroma.x, 0.0), u_fx.param1 * 12.0).b;
        let rim = pow(clamp(1.0 + sdf / 10.0, 0.0, 1.0), 3.0) * 0.45;
        let spec = max(dot(normal, normalize(vec2<f32>(-0.6, -0.8))), 0.0) * rim;
        let rgb = vec3<f32>(r, g, b) * 0.92 + vec3<f32>(0.08, 0.10, 0.14) + vec3<f32>(spec);
        return vec4<f32>(rgb, mask * 0.94);
    } else {
        // Procedural Noise / Texture overlay
        let base = textureSampleLevel(u_src_tex, u_src_samp, screen_uv, 0.0);
        let grain = (hash21(floor(px / max(u_fx.param0, 0.5))) - 0.5) * u_fx.param1 * 0.65;
        return vec4<f32>(clamp(base.rgb + vec3<f32>(grain), vec3<f32>(0.0), vec3<f32>(1.0)), mask);
    }
}
