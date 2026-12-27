// GPU strange-attractor particles.
//
// One module, used by five pipelines:
//   reset_particles, simulate        compute: scatter particles, then RK4-integrate them
//   particle_vs + particle_fs        additive one-pixel splats into an Rgba16Float HDR target
//   fullscreen_vs + fade_fs          dims the HDR target every frame, which leaves the trails
//   fullscreen_vs + composite_fs     tonemaps the HDR target onto the egui frame (or the PNG)
//
// `Params` must match `gpu::Params` byte for byte; a unit test compares the layouts with naga.

struct Params {
    view_proj: mat4x4<f32>,
    coeffs0: vec4<f32>,
    coeffs1: vec4<f32>,
    // xyz: centre of the attractor in its own coordinates, w: scale to roughly [-1, 1].
    center_scale: vec4<f32>,
    // Cosine palette a + b * cos(tau * (c * t + d)), indexed by normalised speed.
    pal_a: vec4<f32>,
    pal_b: vec4<f32>,
    pal_c: vec4<f32>,
    pal_d: vec4<f32>,
    background: vec4<f32>,
    // xyz: where new particles appear, in attractor coordinates; w: half-width of that cube.
    spawn: vec4<f32>,
    step_h: f32,
    substeps: u32,
    kind: u32,
    count: u32,
    seed: u32,
    inject: f32,
    intensity: f32,
    speed_ref: f32,
    exposure: f32,
    encode_srgb: u32,
    // Share of the particles drawn each frame; see `splat_for` in scene.rs.
    draw_share: f32,
    pad0: u32,
}

@group(0) @binding(0) var<uniform> params: Params;
// The compute pipelines bind the particles read-write. The point pipeline binds the same
// buffer read-only, because a vertex shader may not have writable storage.
@group(0) @binding(1) var<storage, read_write> particles: array<vec4<f32>>;
@group(0) @binding(2) var<storage, read> particles_in: array<vec4<f32>>;
@group(0) @binding(3) var hdr_texture: texture_2d<f32>;
@group(0) @binding(4) var hdr_sampler: sampler;

const TAU: f32 = 6.28318530718;
// A particle further than this (squared, in normalised units) has escaped and is respawned.
const ESCAPE_RADIUS_SQ: f32 = 36.0;
const INJECT_SALT: u32 = 0xa511e9b3u;
const DRAW_SALT: u32 = 0x63d83595u;
// A particle slower than this share of the attractor's median speed has settled onto a stable
// equilibrium (Aizawa has one at (0, 0, -1.105), beside its chaotic attractor). It would never
// move again, and every such particle lands on the same pixel, where additive blends serialise
// and the frame cost grows without bound. Recycle it like an escaped one.
const SETTLED_SPEED: f32 = 1e-3;

fn pcg(v: u32) -> u32 {
    let state = v * 747796405u + 2891336453u;
    let word = ((state >> ((state >> 28u) + 4u)) ^ state) * 277803737u;
    return (word >> 22u) ^ word;
}

fn hash2(a: u32, b: u32) -> u32 {
    return pcg(a ^ pcg(b));
}

fn unit_float(h: u32) -> f32 {
    return f32(h >> 8u) * (1.0 / 16777216.0);
}

// A random point in the spawn cube: a tiny "ink drop", or a cloud around the attractor.
fn spawn_point(index: u32) -> vec3<f32> {
    let h0 = hash2(index, params.seed);
    let h1 = pcg(h0);
    let h2 = pcg(h1);
    let unit = vec3(unit_float(h0), unit_float(h1), unit_float(h2)) * 2.0 - 1.0;
    return params.spawn.xyz + unit * params.spawn.w;
}

// dp/dt for the selected attractor. Mirrors `Attractor::derivative` in attractor.rs.
fn deriv(p: vec3<f32>) -> vec3<f32> {
    let a = params.coeffs0;
    let b = params.coeffs1;
    var d: vec3<f32>;
    switch params.kind {
        // Lorenz: sigma, rho, beta
        case 0u: {
            d = vec3(a.x * (p.y - p.x), p.x * (a.y - p.z) - p.y, p.x * p.y - a.z * p.z);
        }
        // Aizawa: a, b, c, d, e, f
        case 1u: {
            let zb = p.z - a.y;
            d = vec3(
                zb * p.x - a.w * p.y,
                a.w * p.x + zb * p.y,
                a.z + a.x * p.z - p.z * p.z * p.z / 3.0
                    - (p.x * p.x + p.y * p.y) * (1.0 + b.x * p.z)
                    + b.y * p.z * p.x * p.x * p.x,
            );
        }
        // Thomas: b
        case 2u: {
            d = vec3(sin(p.y), sin(p.z), sin(p.x)) - a.x * p;
        }
        // Halvorsen: a
        case 3u: {
            d = vec3(
                -a.x * p.x - 4.0 * p.y - 4.0 * p.z - p.y * p.y,
                -a.x * p.y - 4.0 * p.z - 4.0 * p.x - p.z * p.z,
                -a.x * p.z - 4.0 * p.x - 4.0 * p.y - p.x * p.x,
            );
        }
        // Dadras: a, b, c, d, e
        case 4u: {
            d = vec3(
                p.y - a.x * p.x + a.y * p.y * p.z,
                a.z * p.y - p.x * p.z + p.z,
                a.w * p.x * p.y - b.x * p.z,
            );
        }
        // Rossler: a, b, c
        default: {
            d = vec3(-p.y - p.z, p.x + a.x * p.y, a.y + p.z * (p.x - a.z));
        }
    }
    return d;
}

@compute @workgroup_size(256)
fn reset_particles(@builtin(global_invocation_id) id: vec3<u32>) {
    let i = id.x;
    if i >= params.count {
        return;
    }
    particles[i] = vec4(spawn_point(i), 0.0);
}

@compute @workgroup_size(256)
fn simulate(@builtin(global_invocation_id) id: vec3<u32>) {
    let i = id.x;
    if i >= params.count {
        return;
    }
    // A small random share of particles is re-injected at the spawn point every frame, which
    // draws a continuous dye stream through the flow.
    var escaped = unit_float(hash2(i, params.seed ^ INJECT_SALT)) < params.inject;
    var p = particles[i].xyz;
    let h = params.step_h;
    for (var s = 0u; s < params.substeps && !escaped; s += 1u) {
        let k1 = deriv(p);
        let k2 = deriv(p + 0.5 * h * k1);
        let k3 = deriv(p + 0.5 * h * k2);
        let k4 = deriv(p + h * k3);
        p += (h / 6.0) * (k1 + 2.0 * k2 + 2.0 * k3 + k4);
        let local = (p - params.center_scale.xyz) * params.center_scale.w;
        // Phrased so that NaN also counts as escaped.
        escaped = !(dot(local, local) < ESCAPE_RADIUS_SQ);
    }
    let speed = length(deriv(p));
    if escaped || speed < SETTLED_SPEED * params.speed_ref {
        particles[i] = vec4(spawn_point(i), 0.0);
    } else {
        particles[i] = vec4(p, speed);
    }
}

struct ParticleOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) color: vec3<f32>,
}

@vertex
fn particle_vs(@builtin(vertex_index) index: u32) -> ParticleOut {
    var out: ParticleOut;
    // Skipped this frame: put the point beyond the far plane, where it is clipped.
    if unit_float(hash2(index, params.seed ^ DRAW_SALT)) >= params.draw_share {
        out.clip = vec4(0.0, 0.0, 2.0, 1.0);
        return out;
    }
    let particle = particles_in[index];
    let local = (particle.xyz - params.center_scale.xyz) * params.center_scale.w;
    // Attractors are usually drawn with z up; the camera's up axis is y.
    let world = vec3(local.x, local.z, -local.y);
    // Normalised speed: 0 at rest, 0.5 at the attractor's median speed, towards 1 when fast.
    let t = particle.w / (particle.w + params.speed_ref);
    let rgb = params.pal_a.rgb + params.pal_b.rgb * cos(TAU * (params.pal_c.rgb * t + params.pal_d.rgb));
    out.clip = params.view_proj * vec4(world, 1.0);
    out.color = max(rgb, vec3(0.0)) * params.intensity * (0.5 + t);
    return out;
}

@fragment
fn particle_fs(in: ParticleOut) -> @location(0) vec4<f32> {
    return vec4(in.color, 1.0);
}

struct FullscreenOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) uv: vec2<f32>,
}

// One oversized triangle that covers the viewport.
@vertex
fn fullscreen_vs(@builtin(vertex_index) index: u32) -> FullscreenOut {
    let uv = vec2(f32((index << 1u) & 2u), f32(index & 2u));
    var out: FullscreenOut;
    out.clip = vec4(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0, 0.0, 1.0);
    out.uv = uv;
    return out;
}

// Outputs nothing; the pipeline's blend state (dst * constant) does the fading.
@fragment
fn fade_fs() -> @location(0) vec4<f32> {
    return vec4(0.0);
}

fn linear_to_srgb(c: vec3<f32>) -> vec3<f32> {
    let low = c * 12.92;
    let high = 1.055 * pow(c, vec3(1.0 / 2.4)) - 0.055;
    return select(high, low, c <= vec3(0.0031308));
}

fn srgb_to_linear(c: vec3<f32>) -> vec3<f32> {
    let low = c / 12.92;
    let high = pow((c + 0.055) / 1.055, vec3(2.4));
    return select(high, low, c <= vec3(0.04045));
}

@fragment
fn composite_fs(in: FullscreenOut) -> @location(0) vec4<f32> {
    let hdr = textureSample(hdr_texture, hdr_sampler, in.uv).rgb;
    let r = length(in.uv - vec2(0.5));
    // Soft, edgeless glow behind the attractor.
    let glow = params.background.rgb * exp(-6.0 * r * r);
    var color = vec3(1.0) - exp(-(hdr * params.exposure + glow));
    color *= 1.0 - 0.4 * smoothstep(0.4, 0.9, r);
    // Dither in gamma space, where 8-bit steps are even: half a step of noise hides banding
    // in the dark gradient. egui's swapchain is not sRGB and expects gamma-encoded output; an
    // sRGB target (the PNG) gets linear output and encodes it itself.
    let noise = unit_float(hash2(u32(in.clip.x), u32(in.clip.y))) - 0.5;
    let encoded = linear_to_srgb(color) + noise / 255.0;
    if params.encode_srgb != 0u {
        return vec4(encoded, 1.0);
    }
    return vec4(srgb_to_linear(max(encoded, vec3(0.0))), 1.0);
}
