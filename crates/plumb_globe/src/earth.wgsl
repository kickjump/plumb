struct Frame {
    eye: vec4f,      // Orbital origin in ellipsoid-scaled coordinates, and |eye|² - 1.
    sun: vec4f,      // ECEF Sun direction, and whether the target encodes sRGB.
    forward: vec4f,  // Camera axes already scaled for field of view.
    right: vec4f,    // W is the polar-to-equatorial radius ratio.
    up: vec4f,       // W is the view-path sample budget.
}

@group(0) @binding(0) var<uniform> frame: Frame;
@group(0) @binding(1) var earth_sampler: sampler;
@group(0) @binding(2) var day_map: texture_2d<f32>;
@group(0) @binding(3) var night_map: texture_2d<f32>;
@group(0) @binding(4) var surface_map: texture_2d<f32>;
@group(0) @binding(5) var column_sampler: sampler;
@group(0) @binding(6) var optical_columns: texture_2d<f32>;

const PI = 3.14159265359;
const RADIUS_M = 6378137.0;
const RAYLEIGH = vec3f(5.802, 13.558, 33.1) * 0.008;
const MIE = 3.996 * 0.0012;
const MIE_EXTINCTION = 4.44 * 0.0012;
const OZONE = vec3f(0.650, 1.881, 0.085) * 0.025;

struct Vertex {
    @builtin(position) position: vec4f,
    @location(0) ndc: vec2f,
}

@vertex fn vertex(@builtin(vertex_index) index: u32) -> Vertex {
    let p = vec2f(f32((index << 1u) & 2u), f32(index & 2u)) * 2.0 - 1.0;
    return Vertex(vec4f(p, 0.0, 1.0), p);
}

fn transmit(columns: vec3f) -> vec3f {
    return exp(-(RAYLEIGH * columns.x + MIE_EXTINCTION * columns.y + OZONE * columns.z));
}

fn sunlight(point: vec3f, radius: f32, sun: vec3f) -> vec3f {
    let horizon = -sqrt(max(0.0, 1.0 - 1.0 / (radius * radius)));
    let mu = dot(point, sun) / radius;
    let above = mu - horizon;
    // Angular radius of the solar disc. The visible fraction softens the Earth's shadow.
    let visible = smoothstep(-0.00465, 0.00465, above);
    if visible <= 0.0 { return vec3f(0.0); }
    let u = sqrt(clamp(above / (1.0 - horizon), 0.0, 1.0));
    let v = sqrt(clamp((radius - 1.0) / (frame.forward.w - 1.0), 0.0, 1.0));
    let uv = (vec2f(u, v) * 127.0 + 0.5) / 128.0;
    let encoded = textureSampleLevel(optical_columns, column_sampler, uv, 0.0).rgb;
    return visible * transmit(exp(5.0 * encoded) - 1.0);
}

struct Segment {
    radiance: vec3f,
    columns: vec3f,
}

fn densities(radius: f32) -> vec3f {
    let height = max(0.0, (radius - 1.0) * RADIUS_M);
    return vec3f(
        exp(-height / 8000.0) / 8000.0,
        exp(-height / 1200.0) / 1200.0,
        max(0.0, 1.0 - abs(height - 25000.0) / 15000.0) / 25000.0,
    );
}

fn integrate(
    near: f32, far: f32, tangent_offset: vec3f, ray: vec3f, sun: vec3f,
    phase: vec2f, prior: Segment, steps: u32,
) -> Segment {
    // Cluster samples near the surface or tangency, whichever limits this segment.
    let near_dense = abs(near) < abs(far);
    var result = prior;
    var start = near;
    for (var i = 1u; i <= steps; i += 1u) {
        let u = f32(i) / f32(steps);
        let weight = select(u * (2.0 - u), u * u, near_dense);
        let end = mix(near, far, weight);
        let point = tangent_offset + (0.5 * (end + start)) * ray;
        let radius = max(1.0, length(point));
        let columns = densities(radius) * ((end - start) * RADIUS_M);
        let irradiance = sunlight(point, radius, sun) * transmit(result.columns + 0.5 * columns);
        result.radiance += irradiance * (RAYLEIGH * columns.x * phase.x + MIE * columns.y * phase.y);
        result.columns += columns;
        start = end;
    }
    return result;
}

fn reflectance(point: vec3f, ray: vec3f, sun: vec3f, high: bool) -> vec3f {
    let scale = vec3f(1.0, 1.0, frame.right.w);
    let normal = normalize(point / scale);
    let w = length(normal.xy);
    let longitude = atan2(normal.y, normal.x + select(0.0, 1e-8, w < 1e-8));
    let uv = vec2f(0.5 + longitude / (2.0 * PI), 0.5 - atan2(normal.z, w) / PI);
    let albedo = textureSampleLevel(day_map, earth_sampler, uv, 0.0).rgb;
    let day = albedo * (1.0 + 0.48 * exp(-2.5 * dot(albedo, vec3f(0.2126, 0.7152, 0.0722))));
    let night = textureSampleLevel(night_map, earth_sampler, uv, 0.0).r;
    let material = textureSampleLevel(surface_map, earth_sampler, uv, 0.0).rgb;
    let water = smoothstep(0.15, 0.85, material.b);
    let east = vec3f(-sin(longitude), cos(longitude), 0.0);
    let north = cross(normal, east);
    let slope = (255.0 * material.rg - 128.0) * (0.52 / 127.0) * (1.0 - water);
    let terrain = normalize(normal + east * slope.x + north * slope.y);
    let sun_cosine = dot(normal, frame.sun.xyz);
    let eye = normalize(-ray * scale);
    var direct = vec3f(0.0);

    if sun_cosine > -0.00465 {
        let light = max(0.0, dot(terrain, frame.sun.xyz));
        var specular = 0.0;
        if water > 0.0 && sun_cosine > 0.0 {
            let halfway = normalize(frame.sun.xyz + eye);
            let half_cosine = max(0.0, dot(normal, halfway));
            let view_cosine = max(0.001, dot(normal, eye));
            // Beckmann microfacets from a mean-square wave slope of about 0.02.
            if high {
                let m2 = 0.020;
                let c2 = max(0.01, half_cosine * half_cosine);
                let distribution = exp((c2 - 1.0) / (m2 * c2)) / (m2 * c2 * c2);
                let fresnel = 0.0204 + 0.9796 * pow(1.0 - max(0.0, dot(eye, halfway)), 5.0);
                let masking = min(1.0, min(view_cosine, sun_cosine) * 2.0 * half_cosine / max(0.01, dot(eye, halfway)));
                specular = water * distribution * fresnel * masking / (4.0 * view_cosine);
            } else {
                specular = water * pow(half_cosine, 62.0) * 0.18;
            }
        }
        direct = sunlight(point, 1.0, sun) * (day * light + vec3f(specular));
    }

    // Downwelling diffuse light is a hemispheric approximation. The view-path
    // scattering below computes the atmospheric color separately.
    let sky = mix(vec3f(0.40, 0.56, 0.91), vec3f(0.9, 0.45, 0.23), 1.0 - smoothstep(0.0, 0.14, sun_cosine));
    let diffuse = sky * (0.075 * smoothstep(-0.16, 0.42, sun_cosine)) * day;
    let city = night * night * 0.43 * vec3f(1.0, 0.55, 0.27) * (1.0 - smoothstep(-0.16, -0.035, sun_cosine));
    return direct + diffuse + city;
}

fn display_srgb(value: vec3f) -> vec3f {
    return select(12.92 * value, 1.055 * pow(value, vec3f(1.0 / 2.4)) - 0.055, value > vec3f(0.0031308));
}

fn linear_srgb(value: vec3f) -> vec3f {
    return select(value / 12.92, pow((value + 0.055) / 1.055, vec3f(2.4)), value > vec3f(0.04045));
}

fn filmic(color: vec3f) -> vec3f {
    // Apply a filmic shoulder to luminance to keep atmospheric hue stable.
    let luma = dot(color, vec3f(0.2126, 0.7152, 0.0722)) * 1.55;
    let response = (1.84 * luma + 0.10) / (luma * (1.81 * luma + 0.54) + 0.19);
    let mapped = color * 1.55 * response;
    let grey = min(luma * response, 1.0);
    let peak = max(mapped.r, max(mapped.g, mapped.b));
    let chroma = clamp((1.0 - grey) / max(peak - grey, 1e-5), 0.0, 1.0);
    return mix(vec3f(grey), mapped, chroma);
}

fn encode_display(color: vec3f, pixel: vec2f) -> vec4f {
    let noise = fract(52.9829189 * fract(dot(floor(pixel), vec2f(0.06711056, 0.00583715))));
    let display = clamp(display_srgb(filmic(color)) + (noise - 0.5) / 255.0, vec3f(0.0), vec3f(1.0));
    return vec4f(select(display, linear_srgb(display), frame.sun.w > 0.0), 1.0);
}

@fragment fn fragment(in: Vertex) -> @location(0) vec4f {
    let ray = normalize(frame.forward.xyz + in.ndc.x * frame.right.xyz + in.ndc.y * frame.up.xyz);
    let scale = vec3f(1.0, 1.0, frame.right.w);
    let physical_ray = normalize(ray * scale);
    let sun_separation = length(cross(physical_ray, frame.sun.xyz));
    let pixel_angle = max(fwidth(sun_separation) * 0.5, 0.00001);
    let solar_disc = select(0.0, 1.0 - smoothstep(0.00465 - pixel_angle, 0.00465 + pixel_angle, sun_separation),
        dot(physical_ray, frame.sun.xyz) > 0.0);
    let solar_radiance = vec3f(24.0 * solar_disc);
    let centre = -dot(frame.eye.xyz, ray);
    // Use the camera-relative ray's perpendicular distance instead of subtracting
    // two large squared distances at high altitude.
    let side = cross(frame.eye.xyz, ray);
    let side2 = dot(side, side);
    let ground = 1.0 - side2;
    let ground_pixel = max(1e-6, fwidth(ground));
    let outer2 = frame.forward.w * frame.forward.w;
    if side2 >= outer2 || (centre < 0.0 && frame.eye.w + 1.0 >= outer2) {
        if solar_disc == 0.0 { return vec4f(0.0, 0.0, 0.0, 1.0); }
        return encode_display(solar_radiance, in.position.xy);
    }

    let shell = sqrt(outer2 - side2);
    let tangent_offset = cross(ray, side);
    let hit = ground >= 0.0 && centre > 0.0;
    let near = max(-centre, -shell);
    let far = select(shell, -sqrt(max(0.0, ground)), hit);
    if far <= near { return encode_display(solar_radiance, in.position.xy); }

    let sun = normalize(frame.sun.xyz / vec3f(1.0, 1.0, frame.right.w));
    let angle = dot(ray, sun);
    let g = 0.80;
    let phase = vec2f(0.1875 * (1.0 + angle * angle), 0.25 * (1.0 - g * g) / pow(1.0 + g * g - 2.0 * g * angle, 1.5));
    let count = u32(frame.up.w);
    var path = Segment(vec3f(0.0), vec3f(0.0));

    if near < 0.0 && far > 0.0 {
        path = integrate(near, 0.0, tangent_offset, ray, sun, phase, path, count / 2u);
        path = integrate(0.0, far, tangent_offset, ray, sun, phase, path, count / 2u);
    } else {
        path = integrate(near, far, tangent_offset, ray, sun, phase, path, count);
    }

    var color = 0.78 * path.radiance;
    if hit {
        let coverage = smoothstep(-0.5, 0.5, ground / ground_pixel);
        color += reflectance(tangent_offset + far * ray, ray, sun, count > 4u) * transmit(path.columns) * coverage;
    } else {
        color += solar_radiance * transmit(path.columns);
    }

    return encode_display(color, in.position.xy);
}
