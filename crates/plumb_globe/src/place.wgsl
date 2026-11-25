struct PlaceFrame {
    origin: vec4f, // ECEF origin and size of a shadow texel in metres
    clip: mat4x4f,
    shadow_clip: mat4x4f,
    local_eye: vec4f,
    parameters: vec4f, // place opacity, time fade, sketch flag, shadow quality
    times: vec4u, // current, previous, comparison and whether a comparison is enabled
}

@group(1) @binding(0) var<uniform> place: PlaceFrame;
@group(1) @binding(1) var shadow_map: texture_depth_2d;
@group(1) @binding(2) var shadow_sampler: sampler_comparison;

struct PlaceVertex {
    @location(0) local_up: vec4f,
    @location(1) interval: vec2u,
    @location(2) material: u32,
    @location(3) opacity: f32,
    @location(4) normal: vec4f,
}

struct PlaceFragment {
    @builtin(position) pixel: vec4f,
    @location(0) local_up: vec4f,
    @location(1) @interpolate(flat) material: u32,
    @location(2) opacity: f32,
    @location(3) @interpolate(flat) interval: vec2u,
    @location(4) normal: vec3f,
}

@vertex fn place_vertex(in: PlaceVertex) -> PlaceFragment {
    let clip = place.clip * vec4f(in.local_up.xyz, 1.0);
    return PlaceFragment(clip, in.local_up, in.material, in.opacity, in.interval, in.normal.xyz);
}

@vertex fn shadow_vertex(in: PlaceVertex) -> PlaceFragment {
    let clip = place.shadow_clip * vec4f(in.local_up.xyz, 1.0);
    return PlaceFragment(clip, in.local_up, in.material, in.opacity, in.interval, vec3f(0.0));
}

fn present(interval: vec2u, seconds: u32) -> bool {
    return seconds >= interval.x && seconds < interval.y;
}

@fragment fn shadow_fragment(in: PlaceFragment) {
    let current = present(in.interval, place.times.x);
    let previous = present(in.interval, place.times.y);
    // Switch the shadow caster when the visible transition passes its midpoint.
    let caster = select(previous, current, place.parameters.y >= 0.5);
    if (in.material != 0u && !caster) || (in.material >= 3u && in.material <= 6u) {
        discard;
    }
}

fn light_at(local: vec3f, scale: f32) -> f32 {
    if place.parameters.w == 0.0 {
        return 1.0;
    }
    let clip = (place.shadow_clip * vec4f(local, 1.0)).xyz;
    if any(abs(clip.xy) >= vec2f(0.999)) || clip.z <= 0.0 || clip.z >= 1.0 {
        return 1.0;
    }

    let uv = clip.xy * vec2f(0.5, -0.5) + 0.5;
    let z = clip.z - (0.18 + 0.32 * (1.0 - scale)) / 24000.0;
    let center = textureSampleCompareLevel(shadow_map, shadow_sampler, uv, z);
    if place.parameters.w < 2.0 {
        return center;
    }
    let offset = 0.65 / f32(textureDimensions(shadow_map).x);
    return 0.4 * center + 0.15 * (
        textureSampleCompareLevel(shadow_map, shadow_sampler, uv + vec2f(-offset, 0.0), z)
        + textureSampleCompareLevel(shadow_map, shadow_sampler, uv + vec2f(offset, 0.0), z)
        + textureSampleCompareLevel(shadow_map, shadow_sampler, uv + vec2f(0.0, -offset), z)
        + textureSampleCompareLevel(shadow_map, shadow_sampler, uv + vec2f(0.0, offset), z)
    );
}

fn surface_normal(local: vec3f, up: vec3f, material: u32, height_ratio: f32, eye: vec3f) -> vec3f {
    let gradient = cross(dpdy(local), dpdx(local));
    let flat = gradient * inverseSqrt(max(dot(gradient, gradient), 1e-14));
    let horizontal = material == 1u || material == 2u;
    let reference = select(up, eye, material >= 7u || (horizontal && height_ratio < 1.5));
    let oriented = select(-flat, flat, dot(flat, reference) >= 0.0);
    return select(up, oriented, dot(flat, flat) > 0.1);
}

fn model_color(material: u32) -> vec3f {
    switch material {
        case 1u: { return vec3f(0.61, 0.59, 0.54); }
        case 2u: { return vec3f(0.51, 0.49, 0.44); }
        case 3u: { return vec3f(0.40, 0.36, 0.27); }
        case 4u: { return vec3f(0.36, 0.38, 0.40); }
        case 5u: { return vec3f(0.44, 0.45, 0.46); }
        case 6u: { return vec3f(0.23, 0.20, 0.18); }
        case 8u: { return vec3f(0.65, 0.29, 0.065); }
        default: { return vec3f(0.28, 0.26, 0.22); }
    }
}

fn paper(local: vec3f, light: f32, material: u32, roof_edge: f32) -> vec3f {
    let stock = vec3f(0.94, 0.87, 0.71);
    let ink = vec3f(0.14, 0.13, 0.10);
    let direction = vec3f(0.3, -0.7, 0.5);
    let pencil = dot(local, direction) * 0.26;
    let stroke = (0.5 - abs(fract(pencil) - 0.5));
    let width = fwidth(pencil);
    let hatch = (1.0 - smoothstep(0.06, 0.15 + width, stroke)) * (1.0 - smoothstep(0.45, 1.0, width));
    let body_ink = select(0.38, 0.27, material <= 2u);
    let material_ink = select(0.0, body_ink, material > 0u);
    return mix(stock, ink, clamp(material_ink + (1.0 - light) * (0.13 + hatch * 0.25) + roof_edge * 0.45, 0.0, 0.92));
}

fn diffuse_imagery(up: vec3f, altitude: f32, direct: f32, shadow: f32) -> vec3f {
    let uv = vec2f(0.5 + atan2(up.y, up.x) / (2.0 * PI), 0.5 - asin(up.z) / PI);
    let background = textureSampleLevel(day_map, earth_sampler, uv, 0.0).rgb;
    var albedo = background;
    if frame.imagery.w > 0.0 {
        let mosaic = daily_sample(uv);
        albedo = mix(background, mosaic.rgb, mosaic.a);
    }
    let beam = sunlight(altitude, 1.0, 0.0);
    return albedo * (vec3f(0.077, 0.088, 0.12) + beam * direct * shadow);
}

@fragment fn place_fragment(in: PlaceFragment) -> @location(0) vec4f {
    let local = in.local_up.xyz;
    let physical = place.origin.xyz + local;
    let scale = vec3f(1.0, 1.0, frame.right.w);
    let at = normalize(physical / scale);
    let up = normalize(at / scale);
    let eye = normalize(place.local_eye.xyz - local);
    let ground = in.material == 0u;
    let normal = select(
        surface_normal(local, up, in.material, in.local_up.w, eye),
        in.normal * inverseSqrt(max(1e-6, dot(in.normal, in.normal))),
        ground
    );
    let sun = normalize(frame.sun.xyz / scale);
    let altitude = max(0.0, dot(up, frame.sun.xyz));
    let direct = max(0.0, dot(normal, frame.sun.xyz));
    // Offset steep ground by up to one shadow texel to suppress self-shadow
    // stripes from the coarse DEM. Keep flat-ground shadow measurements unbiased.
    let relief_bias = select(0.0, place.origin.w * smoothstep(0.025, 0.24, 1.0 - dot(normal, up)), ground);
    let shadow = light_at(local + normal * relief_bias, direct);
    let old = present(in.interval, place.times.y);
    let now = present(in.interval, place.times.x);
    let before = present(in.interval, place.times.z);
    let comparing = !ground && place.times.w != 0u;
    let removed = comparing && before && !now;
    let added = comparing && !before && now;
    let visibility = mix(f32(old), f32(now || removed), place.parameters.y);
    let sketch = place.parameters.z > 0.5;
    let boundary = select(1.0, max(in.opacity, 1.0 - shadow), ground && !sketch);
    let alpha = place.parameters.x * visibility * boundary;
    let edge = fwidth(in.local_up.w);
    let inked = select(0.0, 1.0 - smoothstep(edge * 0.25, edge * 1.35 + 0.0001, 1.0 - in.local_up.w),
        in.material > 0u && in.local_up.w > 0.0 && in.local_up.w <= 1.0);
    let distance = length(place.local_eye.xyz - local);
    let air = exp(-distance / 35000.0);
    var color: vec3f;

    if sketch {
        let shaded = min(1.0, (max(0.1, direct) * shadow + 0.1) / max(0.3, altitude + 0.1));
        color = paper(local, shaded, in.material, inked);
    } else if ground {
        if place.local_eye.w > 0.0 && place.parameters.x >= 1.0 && in.opacity >= 0.999 && altitude > 0.0 {
            color = diffuse_imagery(up, altitude, direct, shadow) * air;
        } else {
            color = reflectance_lit(at, eye, sun, vec3f(air), vec4f(normal, in.opacity), shadow);
        }
        let haze = vec3f(0.12, 0.20, 0.32) * (1.0 - air) * smoothstep(0.0, 0.3, altitude);
        color += haze;
    } else {
        let beam = sunlight(dot(at, sun), 1.0, 0.0);
        let diffuse = mix(vec3f(0.018, 0.022, 0.032), vec3f(0.24, 0.27, 0.31), smoothstep(0.0, 0.22, altitude));
        color = model_color(in.material) * (diffuse + beam * direct * shadow) * air;
    }

    if added { color = mix(color, vec3f(0.07, 0.56, 0.33), 0.72); }
    if removed { color = mix(color, vec3f(0.75, 0.23, 0.10), 0.70); }

    // Discard fully inactive geometry without writing its depth.
    if alpha <= 0.001 { discard; }
    let exposure = 1.0 + 0.73 * smoothstep(-0.035, 0.04, dot(up, frame.sun.xyz))
        * (1.0 - smoothstep(0.10, 0.32, altitude));
    let encoded = encode_display(color * select(exposure, 1.0, sketch), in.pixel.xy);
    return vec4f(encoded.rgb, alpha * select(1.0, 0.61, removed));
}
