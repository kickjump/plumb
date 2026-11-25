struct PlaceFrame {
    origin: vec4f, // ECEF origin and size of a shadow texel in metres
    clip: mat4x4f,
    shadow_clip: mat4x4f,
    local_eye: vec4f, // w is inverse shadow depth range
    parameters: vec4f, // place opacity, time fade, sketch flag, shadow quality
    times: vec4u, // ordered high/low words for current and previous seconds
    comparison: vec4u, // ordered high/low words and the enabled flag
    survey_limits: vec4u, // ends of the current and reference rectangle lists
}

@group(1) @binding(0) var<uniform> place: PlaceFrame;
@group(1) @binding(1) var shadow_map: texture_depth_2d;
@group(1) @binding(2) var shadow_sampler: sampler_comparison;
@group(1) @binding(3) var<uniform> survey_bounds: array<vec4f, 864>;

struct PlaceVertex {
    @location(0) local_up: vec4f,
    @location(1) interval: vec4u,
    @location(2) material: u32,
    @location(3) surface_x: f32,
    @location(4) surface_data: u32,
}

struct PlaceFragment {
    @builtin(position) pixel: vec4f,
    @location(0) local_up: vec4f,
    @location(1) @interpolate(flat) material: u32,
    @location(2) opacity: f32,
    @location(3) @interpolate(flat) interval: vec4u,
    @location(4) normal: vec3f,
    @location(5) @interpolate(flat) roof_sample: vec2f,
}

@vertex fn place_vertex(in: PlaceVertex) -> PlaceFragment {
    let clip = place.clip * vec4f(in.local_up.xyz, 1.0);
    let building = in.material == 1u || in.material == 2u;
    let normal = unpack4x8snorm(in.surface_data).xyz;
    let roof_sample = vec2f(in.surface_x, bitcast<f32>(in.surface_data));
    return PlaceFragment(clip, in.local_up, in.material, select(in.surface_x, 1.0, building),
        in.interval, normal, roof_sample);
}

@vertex fn shadow_vertex(in: PlaceVertex) -> PlaceFragment {
    let clip = place.shadow_clip * vec4f(in.local_up.xyz, 1.0);
    return PlaceFragment(clip, in.local_up, in.material, 1.0, in.interval, vec3f(0.0), vec2f(0.0));
}

fn earlier(a: vec2u, b: vec2u) -> bool {
    return a.x < b.x || (a.x == b.x && a.y < b.y);
}

fn present(interval: vec4u, seconds: vec2u) -> bool {
    return !earlier(seconds, interval.xy) && (earlier(seconds, interval.zw) || all(interval.zw == vec2u(0xffffffffu)));
}

fn geographic_angles(physical: vec3f) -> vec2f {
    let polar = frame.right.w;
    let eccentricity = 1.0 - polar * polar;
    let p = length(physical.xy);
    let auxiliary = normalize(vec2f(polar * p, physical.z));
    let c = auxiliary.x;
    let s = auxiliary.y;
    let latitude = atan2(physical.z + eccentricity * RADIUS_M / polar * s * s * s,
        p - eccentricity * RADIUS_M * c * c * c);
    return vec2f(atan2(physical.y, physical.x), latitude);
}

fn surveyed(position: vec2f, start: u32, end: u32) -> bool {
    for (var index = start; index < end; index++) {
        let bounds = survey_bounds[index];
        if all(position >= bounds.xy) && all(position <= bounds.zw) { return true; }
    }
    return false;
}

@fragment fn shadow_fragment(in: PlaceFragment) {
    let current = present(in.interval, place.times.xy);
    let previous = present(in.interval, place.times.zw);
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
    let z = clip.z - (0.18 + 0.32 * (1.0 - scale)) * place.local_eye.w;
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

fn surface_normal(gradient: vec3f, up: vec3f, material: u32, height_ratio: f32, eye: vec3f) -> vec3f {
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

fn paper(pencil: f32, width: f32, light: f32, material: u32, roof_edge: f32) -> vec3f {
    let stock = vec3f(0.94, 0.87, 0.71);
    let ink = vec3f(0.14, 0.13, 0.10);
    let stroke = (0.5 - abs(fract(pencil) - 0.5));
    let hatch = (1.0 - smoothstep(0.06, 0.15 + width, stroke)) * (1.0 - smoothstep(0.45, 1.0, width));
    let body_ink = select(select(0.38, 0.27, material == 1u), 0.34, material == 2u);
    let material_ink = select(0.0, body_ink, material > 0u);
    return mix(stock, ink, clamp(material_ink + (1.0 - light) * (0.13 + hatch * 0.25) + roof_edge * 0.45, 0.0, 0.92));
}

@fragment fn place_fragment(in: PlaceFragment) -> @location(0) vec4f {
    let local = in.local_up.xyz;
    let gradient = cross(dpdy(local), dpdx(local));
    let edge = fwidth(in.local_up.w);
    let physical = place.origin.xyz + local;
    let ground = in.material == 0u;
    let building = in.material == 1u || in.material == 2u;
    let sketch = place.parameters.z > 0.5;
    let predict = frame.photo.w == 1.0 || frame.photo.w == 3.0;
    let observed_context = !sketch && frame.photo.x > 0.0 && frame.photo.w != 1.0;
    var pencil = 0.0;
    var pencil_width = 0.0;
    if sketch {
        // Fragment derivatives stay in uniform control flow before an opaque photo can return.
        pencil = dot(local, vec3f(0.3, -0.7, 0.5)) * 0.26;
        pencil_width = fwidth(pencil);
    }
    let photo_ground = ground && !sketch && frame.photo.y >= 0.0;
    var photo = vec4f(0.0);
    var photo_angles = vec2f(0.0);
    if photo_ground {
        photo_angles = geographic_angles(physical);
        photo = ground_photograph(photo_angles);
        // Opaque photo pixels need no modeled reflectance, horizon light or shadow lookup.
        if photo.a >= 0.999 && place.parameters.x >= 0.58 && in.opacity >= 0.999
            && !predict && place.comparison.z == 0u {
            return vec4f(display_photo(photo.rgb), 1.0);
        }
    }
    let scale = vec3f(1.0, 1.0, frame.right.w);
    let at = normalize(physical / scale);
    let up = normalize(at / scale);
    let eye = normalize(place.local_eye.xyz - local);
    let normal = select(
        surface_normal(gradient, up, in.material, in.local_up.w, eye),
        in.normal * inverseSqrt(max(1e-6, dot(in.normal, in.normal))),
        ground
    );
    let sun = normalize(frame.sun.xyz / scale);
    let altitude = max(0.0, dot(up, frame.sun.xyz));
    let direct = max(0.0, dot(normal, frame.sun.xyz));
    // Offset steep ground by up to one shadow texel to suppress self-shadow
    // stripes from the coarse DEM. Keep flat-ground shadow measurements unbiased.
    let relief_bias = select(0.0, place.origin.w * smoothstep(0.025, 0.24, 1.0 - dot(normal, up)), ground);
    var shadow = 1.0;
    if frame.photo.y < 0.0 || predict {
        shadow = light_at(local + normal * relief_bias, direct);
    }
    let old = ground || present(in.interval, place.times.zw);
    let now = ground || present(in.interval, place.times.xy);
    let before = present(in.interval, place.comparison.xy);
    var comparison_surveyed = true;
    if place.comparison.z != 0u {
        let angular = geographic_angles(physical);
        comparison_surveyed = surveyed(angular, 0u, place.survey_limits.x)
            && surveyed(angular, place.survey_limits.x, place.survey_limits.y);
    }
    let comparing = !ground && place.comparison.z != 0u && comparison_surveyed;
    let removed = comparing && before && !now;
    let added = comparing && !before && now;
    let visibility = mix(f32(old || (comparing && before)), f32(now || removed), place.parameters.y);
    // A computed shadow cannot extend the terrain patch beyond its feathered edge.
    let ground_boundary = select(max(in.opacity, 1.0 - shadow), in.opacity, photo_ground);
    let boundary = select(1.0, ground_boundary, ground && !sketch);
    let ground_blend = smoothstep(0.0, 0.58, place.parameters.x);
    let opacity = select(place.parameters.x, ground_blend, photo_ground);
    let alpha = opacity * visibility * boundary;
    let inked = select(0.0, 1.0 - smoothstep(edge * 0.25, edge * 1.35 + 0.0001, 1.0 - in.local_up.w),
        in.material > 0u && in.local_up.w > 0.0 && in.local_up.w <= 1.0);
    let distance = length(place.local_eye.xyz - local);
    let air = exp(-distance / 35000.0);
    var color: vec3f;

    if sketch {
        let shaded = min(1.0, (max(0.1, direct) * shadow + 0.1) / max(0.3, altitude + 0.1));
        color = paper(pencil, pencil_width, shaded, in.material, inked);
    } else if photo_ground {
        color = photograph_and_context(photo_angles, photo) * photo_exposure(up);
        let phase = fract((in.pixel.x + in.pixel.y) / 9.0);
        let strokes = 1.0 - smoothstep(0.045, 0.16, abs(phase - 0.5));
        if frame.photo.w == 3.0 {
            let strength = 1.0 - shadow;
            let covered = photo.a * smoothstep(0.38, 0.67, strength);
            let edge = 1.0 - smoothstep(0.04, 0.18, abs(strength - 0.59));
            let casing = 1.0 - smoothstep(0.11, 0.23, abs(phase - 0.5));
            color = mix(color, vec3f(0.012, 0.008, 0.018), covered * max(casing, edge) * 0.49);
            color = mix(color, vec3f(0.91, 0.81, 0.69), covered * max(strokes, edge) * 0.60);
        } else if frame.photo.w == 1.0 {
            let prediction = smoothstep(0.38, 0.78, 1.0 - shadow) * strokes * 0.32;
            color = mix(color, vec3f(0.035, 0.67, 0.94), prediction);
        }
    } else if ground {
        let radius = length(physical / scale) / RADIUS_M;
        let transmission = transmit(densities(0.5 * (radius + length(frame.eye.xyz))) * distance);
        color = vec3f(0.0);
        if photo.a < 0.999 {
            color = reflectance_lit(at, eye, sun, transmission, vec4f(normal, in.opacity), shadow);
        }
        let haze = vec3f(0.12, 0.20, 0.32) * (vec3f(1.0) - transmission) * smoothstep(0.0, 0.3, altitude);
        color += haze;
    } else if observed_context {
        // Undraped geometry shares the surrounding image's daylight context.
        let daylight = 0.46 + 0.38 * max(0.0, dot(normal, up));
        color = model_color(in.material) * daylight * air;
    } else {
        let beam = sunlight(dot(at, sun), 1.0, 0.0);
        let diffuse = mix(vec3f(0.018, 0.022, 0.032), vec3f(0.24, 0.27, 0.31), smoothstep(0.0, 0.22, altitude));
        let fill = mix(0.0, 0.22, frame.photo.x);
        color = model_color(in.material) * (diffuse + vec3f(fill) + beam * direct * shadow) * air;
    }

    var building_photo = vec4f(0.0);
    if building && !sketch && frame.photo.x > 0.0 && !comparing {
        let roof = in.local_up.w > 1.5;
        var angles = in.roof_sample;
        if roof { angles = geographic_angles(physical); }
        building_photo = ground_photograph(angles);
        let face = 0.49 + 0.23 * abs(dot(normal, normalize(vec3f(0.8, -0.4, 0.3))));
        building_photo = vec4f(building_photo.rgb * select(face, 1.0, roof) * photo_exposure(up),
            building_photo.a);
        if in.material == 2u {
            let spacing = abs(fract((in.pixel.x + in.pixel.y) / 14.0) - 0.5);
            let stroke = 1.0 - smoothstep(0.04, 0.13, spacing);
            building_photo = vec4f(mix(building_photo.rgb, vec3f(0.78, 0.48, 0.14), stroke * 0.34),
                building_photo.a);
        }
    }

    if ground && !comparison_surveyed {
        let stripe = (in.pixel.x + in.pixel.y) / 12.0;
        let hatch = 1.0 - smoothstep(0.11, 0.19, abs(fract(stripe) - 0.5));
        color = mix(color, vec3f(dot(color, vec3f(0.2126, 0.7152, 0.0722))), 0.6) * (1.0 - 0.2 * hatch);
    }
    if added { color = mix(color, vec3f(0.07, 0.56, 0.33), 0.72); }
    if removed { color = mix(color, vec3f(0.75, 0.23, 0.10), 0.70); }

    // Discard fully inactive geometry without writing its depth.
    if alpha <= 0.001 { discard; }
    let observer_sun = dot(frame.eye.xyz, sun) * inverseSqrt(frame.eye.w + 1.0);
    let exposure = 1.0 + 0.38 * (1.0 - smoothstep(-0.45, 0.10, observer_sun));
    let encoded = encode_display(color * select(exposure, 1.0, sketch || observed_context), in.pixel.xy);
    let display = select(mix(encoded.rgb, display_photo(building_photo.rgb), building_photo.a),
        display_photo(color), photo_ground);
    return vec4f(display, alpha * select(1.0, 0.61, removed));
}

// Local relief and shadow visibility affect this material pass. The Earth pass
// keeps its analytic material and direct-light path.
fn reflectance_lit(point: vec3f, eye: vec3f, sun: vec3f, transmission: vec3f, relief: vec4f, visibility: f32) -> vec3f {
    let scale = vec3f(1.0, 1.0, frame.right.w);
    let normal = normalize(point / scale);
    let w = length(normal.xy);
    let longitude = atan2(normal.y, normal.x + select(0.0, 1e-8, w < 1e-8));
    let uv = vec2f(0.5 + longitude / (2.0 * PI), 0.5 - atan2(normal.z, w) / PI);
    let albedo = textureSampleLevel(day_map, earth_sampler, uv, 0.0).rgb;
    let day = albedo * (0.82 + 0.45 * exp(-3.4 * dot(albedo, vec3f(0.2126, 0.7152, 0.0722))));
    let sun_cosine = dot(normal, frame.sun.xyz);
    var night = textureSampleLevel(night_map, earth_sampler, uv, 0.0).r;
    var observed = vec4f(0.0);
    if frame.imagery.w > 0.0 {
        if sun_cosine > 0.0 {
            observed = daily_sample(uv);
        } else if frame.imagery.z > 0.0 {
            let lights = tile_sample(uv, i32(frame.imagery.z), true);
            // The composite is an sRGB grayscale image. Use display intensity
            // here because the city-emission curve below squares the input.
            night = mix(night, display_srgb(lights.rgb).r, lights.a);
        }
    }
    let material = textureSampleLevel(surface_map, earth_sampler, uv, 0.0).rgb;
    let water = smoothstep(0.15, 0.85, material.b);
    let east = select(vec3f(0.0, 1.0, 0.0), vec3f(-normal.y, normal.x, 0.0) / max(w, 1e-8), w > 1e-8);
    let north = cross(normal, east);
    let slope = (255.0 * material.rg - 128.0) * (0.52 / 127.0) * (1.0 - water);
    let terrain = normalize(mix(normal + east * slope.x + north * slope.y, relief.xyz, relief.w * (1.0 - water)));
    let view_cosine = max(0.001, dot(normal, eye));
    // The day texture also carries suspended sediment and shallow-water color.
    let escape = 1.0 - interface_fresnel(view_cosine);
    let entering = 1.0 - interface_fresnel(max(sun_cosine, 0.35));
    let ocean = (albedo * vec3f(0.71, 0.64, 0.70) + vec3f(0.0009, 0.0077, 0.027)) * escape * entering;
    let cloud = observed.a * smoothstep(0.065, 0.135, min(observed.r, min(observed.g, observed.b)));
    let observed_color = max(vec3f(0.0), observed.rgb - vec3f(0.009)) * vec3f(0.95, 1.03, 1.05);
    let surface = mix(mix(day, ocean, water), observed_color, observed.a);
    var direct = vec3f(0.0);
    var highlight = vec3f(0.0);

    if sun_cosine > -0.00465 {
        let light = max(0.0, dot(terrain, frame.sun.xyz));
        let beam = sunlight(dot(point, sun), 1.0, 0.0) * transmission;
        direct = beam * surface * light;
        if water > 0.0 && sun_cosine > 0.0 && frame.up.w > 4.0 {
            let specular = water * (1.0 - cloud) * glitter(normal, eye, frame.sun.xyz, view_cosine, sun_cosine, ocean_wind(point));
            // Adapt the camera white balance for the sunlit reflection.
            let neutral = dot(beam, vec3f(0.2126, 0.7152, 0.0722));
            highlight = specular * mix(beam, vec3f(neutral), 0.92);
        }
    }

    let sky = mix(vec3f(0.40, 0.56, 0.91), vec3f(0.9, 0.45, 0.23), 1.0 - smoothstep(0.0, 0.14, sun_cosine));
    let diffuse = sky * (0.075 * smoothstep(-0.16, 0.42, sun_cosine)) * surface;
    let reflected_sky = water * (1.0 - cloud) * indirect_sun(sun_cosine, 0.0) * (1.0 - escape);
    let city = night * night * 0.43 * vec3f(1.0, 0.55, 0.27) * (1.0 - smoothstep(-0.16, -0.035, sun_cosine));
    return visibility * (direct + highlight) + (diffuse + reflected_sky + city) * transmission;
}
