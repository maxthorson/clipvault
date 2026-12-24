struct Look {
    // Where the picture goes, in pixels, and the rounded box it stays inside.
    place: vec4f,
    box: vec4f,
    target_size: vec2f,
    radius: f32,
    turns: u32,
    // Brightness and the two colours, each from the four channels of its texture.
    pick_a: vec4f,
    pick_b: vec4f,
    pick_c: vec4f,
    // From those three and a one to red, green and blue.
    red: vec4f,
    green: vec4f,
    blue: vec4f,
    // Half the pixels of a picture that one screen pixel covers, and samples across it.
    reach: vec2f,
    taps: u32,
    // 0 plain, 1 wide colours, 2 PQ, 3 HLG.
    curve: u32,
    chroma_shift: vec2f,
    peak: f32,
    linear_target: u32,
}

@group(0) @binding(0) var<uniform> look: Look;
@group(0) @binding(1) var smooth_sampler: sampler;
@group(0) @binding(2) var plane_a: texture_2d<f32>;
@group(0) @binding(3) var plane_b: texture_2d<f32>;
@group(0) @binding(4) var plane_c: texture_2d<f32>;

struct Corner { @builtin(position) at: vec4f, @location(0) uv: vec2f }

@vertex fn corner(@builtin(vertex_index) i: u32) -> Corner {
    let unit = vec2f(f32(i & 1u), f32(i >> 1u));
    let at = look.place.xy + unit * look.place.zw;
    var uv = unit;
    switch look.turns {
        case 1u: { uv = vec2f(unit.y, 1.0 - unit.x); }
        case 2u: { uv = 1.0 - unit; }
        case 3u: { uv = vec2f(1.0 - unit.y, unit.x); }
        default: {}
    }
    let clip = at / look.target_size * 2.0 - 1.0;
    return Corner(vec4f(clip.x, -clip.y, 0.0, 1.0), uv);
}

fn from_pq(e: vec3f) -> vec3f {
    let p = pow(max(e, vec3f(0.0)), vec3f(1.0 / 78.84375));
    return pow(max(p - 0.8359375, vec3f(0.0)) / (18.8515625 - 18.6875 * p), vec3f(1.0 / 0.1593017578125)) * 10000.0;
}

fn from_hlg(e: vec3f) -> vec3f {
    let scene = select((exp((e - 0.55991073) / 0.17883277) + 0.28466892) / 12.0, e * e / 3.0, e <= vec3f(0.5));
    let bright = dot(scene, vec3f(0.2627, 0.6780, 0.0593));
    return scene * pow(max(bright, 1e-6), 0.2) * 1000.0;
}

// Untouched up to 70 % of white. Everything above is pressed into the rest.
fn press(x: f32) -> f32 {
    let knee = 0.7;
    if x <= knee { return x; }
    let t = (x - knee) / (1.0 - knee);
    let most = (look.peak - knee) / (1.0 - knee);
    return min(knee + (1.0 - knee) * t * (1.0 + t / (most * most)) / (1.0 + t), 1.0);
}

fn to_709(c: vec3f) -> vec3f {
    return vec3f(dot(c, vec3f(1.6605, -0.5876, -0.0728)), dot(c, vec3f(-0.1246, 1.1329, -0.0083)), dot(c, vec3f(-0.0182, -0.1006, 1.1187)));
}

fn encode(c: vec3f) -> vec3f {
    return select(1.055 * pow(max(c, vec3f(0.0031308)), vec3f(1.0 / 2.4)) - 0.055, c * 12.92, c <= vec3f(0.0031308));
}
fn decode(c: vec3f) -> vec3f {
    return select(pow((c + 0.055) / 1.055, vec3f(2.4)), c / 12.92, c <= vec3f(0.04045));
}

fn gone_from_box(at: vec2f) -> f32 {
    let half = look.box.zw * 0.5;
    let q = abs(at - look.box.xy - half) - half + look.radius;
    return length(max(q, vec2f(0.0))) + min(max(q.x, q.y), 0.0) - look.radius;
}

@fragment fn color(in: Corner) -> @location(0) vec4f {
    // A big picture in a small place: average what each pixel covers, or fine text flickers.
    var sum = vec3f(0.0);
    let n = look.taps;
    for (var y = 0u; y < n; y++) {
        for (var x = 0u; x < n; x++) {
            let uv = in.uv + ((vec2f(f32(x), f32(y)) + 0.5) / f32(n) * 2.0 - 1.0) * look.reach;
            sum += vec3f(
                dot(textureSampleLevel(plane_a, smooth_sampler, uv, 0.0), look.pick_a),
                dot(textureSampleLevel(plane_b, smooth_sampler, uv + look.chroma_shift, 0.0), look.pick_b),
                dot(textureSampleLevel(plane_c, smooth_sampler, uv + look.chroma_shift, 0.0), look.pick_c));
        }
    }
    let abc = vec4f(sum / f32(n * n), 1.0);
    var c = clamp(vec3f(dot(abc, look.red), dot(abc, look.green), dot(abc, look.blue)), vec3f(0.0), vec3f(1.0));
    if look.curve == 1u {
        c = encode(clamp(to_709(pow(c, vec3f(2.4))), vec3f(0.0), vec3f(1.0)));
    } else if look.curve >= 2u {
        var light = from_hlg(c);
        if look.curve == 2u { light = from_pq(c); }
        // 203 nits is what ordinary white is drawn at in HDR.
        light = max(to_709(light / 203.0), vec3f(0.0));
        // Pressing the brightest channel and scaling the others keeps the hue.
        let top = max(light.r, max(light.g, light.b));
        c = encode(clamp(light * (press(top) / max(top, 1e-6)), vec3f(0.0), vec3f(1.0)));
    }
    if look.linear_target == 1u { c = decode(c); }
    let alpha = clamp(0.5 - gone_from_box(in.at.xy), 0.0, 1.0);
    return vec4f(c * alpha, alpha);
}
