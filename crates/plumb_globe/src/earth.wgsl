struct Frame {
    eye: vec4f,      // Orbital origin in ellipsoid-scaled coordinates, and |eye|² - 1.
    sun: vec4f,      // ECEF Sun direction, and whether the target encodes sRGB.
    forward: vec4f,  // Camera axes already scaled for field of view.
    right: vec4f,    // W is the polar-to-equatorial radius ratio.
    up: vec4f,       // W is the view-path sample budget.
    imagery: vec4f,  // Coarse, fine and night matrix levels, then an enabled flag.
    photo_detail: vec4f,
    photo_overview: vec4f,
    photo: vec4f, // Opacity, detail weight, overview available, presentation mode.
}

@group(0) @binding(0) var<uniform> frame: Frame;
@group(0) @binding(1) var earth_sampler: sampler;
@group(0) @binding(2) var day_map: texture_2d<f32>;
@group(0) @binding(3) var night_map: texture_2d<f32>;
@group(0) @binding(4) var surface_map: texture_2d<f32>;
@group(0) @binding(5) var column_sampler: sampler;
@group(0) @binding(6) var optical_columns: texture_2d<f32>;
@group(0) @binding(7) var tile_atlas: texture_2d<f32>;
@group(0) @binding(8) var tile_pages: texture_2d<f32>;
@group(0) @binding(9) var ground_detail: texture_2d<f32>;
@group(0) @binding(10) var ground_overview: texture_2d<f32>;

const PI = 3.14159265359;
const RADIUS_M = 6378137.0;
const RAYLEIGH = vec3f(5.802, 16.1, 27.8) * 0.008;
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

fn column_height(radius: f32) -> f32 {
    return sqrt(clamp((radius - 1.0) / (frame.forward.w - 1.0), 0.0, 1.0));
}

fn sun_visibility(above: f32) -> f32 {
    return smoothstep(-0.00465, 0.00465, above);
}

fn column_uv(u: f32, v: f32, y: f32) -> vec2f {
    return (vec2f(u, v) * 127.0 + vec2f(0.5, y)) / vec2f(128.0, 288.0);
}

fn sunlight(mu: f32, radius: f32, v: f32) -> vec3f {
    let horizon = -sqrt(max(0.0, 1.0 - 1.0 / (radius * radius)));
    let above = mu - horizon;
    // Angular radius of the solar disc. The visible fraction softens the Earth's shadow.
    let visible = sun_visibility(above);
    if visible <= 0.0 { return vec3f(0.0); }
    let u = sqrt(clamp(above / (1.0 - horizon), 0.0, 1.0));
    let uv = column_uv(u, v, 0.5);
    let encoded = textureSampleLevel(optical_columns, column_sampler, uv, 0.0).rgb;
    return visible * encoded * encoded;
}

fn indirect_sun(mu: f32, v: f32) -> vec3f {
    let u = clamp((mu + 0.2) / 1.2, 0.0, 1.0);
    let uv = (vec2f(u, v) * 31.0 + vec2f(0.5, 128.5)) / vec2f(128.0, 288.0);
    let encoded = textureSampleLevel(optical_columns, column_sampler, uv, 0.0).rgb;
    return encoded * encoded;
}

struct Segment {
    radiance: vec3f,
    columns: vec3f,
}

fn densities(radius: f32) -> vec3f {
    let height = max(0.0, (radius - 1.0) * RADIUS_M);
    return vec3f(
        exp(-height / 8000.0) / 8000.0,
        0.68 * exp(-height / 1200.0) / 1200.0 + 0.32 * exp(-height / 8500.0) / 8500.0,
        max(0.0, 1.0 - abs(height - 25000.0) / 15000.0) / 15000.0,
    );
}

fn scattering(mu: f32, radius: f32, columns: vec3f, phase: vec2f) -> vec3f {
    let v = column_height(radius);
    let rayleigh = RAYLEIGH * columns.x;
    let mie = MIE * columns.y;
    let direct = sunlight(mu, radius, v) * (rayleigh * phase.x + mie * phase.y);
    let indirect = indirect_sun(mu, v) * (rayleigh + mie);
    return direct + indirect;
}

// Densest-point-to-space view columns. Subtract the sparser endpoint for
// partial paths, and split rays that cross tangency into two outward paths.
fn outward_columns(radius: f32, mu: f32) -> vec3f {
    let horizon = -sqrt(max(0.0, 1.0 - 1.0 / (radius * radius)));
    let u = sqrt(clamp((mu - horizon) / (1.0 - horizon), 0.0, 1.0));
    let uv = column_uv(u, column_height(radius), 160.5);
    return exp(5.7 * textureSampleLevel(optical_columns, column_sampler, uv, 0.0).rgb) - 1.0;
}

fn integrate_low(
    near: f32, far: f32, shell: f32, tangent: vec3f, ray: vec3f, sun: vec3f,
    phase: vec2f, prior: Segment,
) -> Segment {
    let near_dense = abs(near) < abs(far);
    let dense = select(far, near, near_dense);
    let thin = select(near, far, near_dense);
    let radius = max(1.0, length(tangent + dense * ray));
    var columns = outward_columns(radius, abs(dense) / radius);

    if abs(thin) < shell {
        let top_radius = length(tangent + thin * ray);
        columns = max(vec3f(0.0), columns - outward_columns(top_radius, abs(thin) / top_radius));
    }

    // Sample near one Rayleigh scale height along the path. Integrate
    // constant illumination analytically over the measured optical depth.
    let representative = mix(dense, thin, mix(0.22, 0.08, abs(dense) / shell));
    let p = tangent + representative * ray;
    let sample_radius = max(1.0, length(p));
    let optical_depth = RAYLEIGH * columns.x + MIE_EXTINCTION * columns.y + OZONE * columns.z;
    let average = (1.0 - exp(-optical_depth)) / max(vec3f(1e-5), optical_depth);
    let radiance = transmit(prior.columns) * average * scattering(dot(p, sun) / sample_radius, sample_radius, columns, phase);
    return Segment(prior.radiance + radiance, prior.columns + columns);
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
        let view = transmit(result.columns + 0.5 * columns);
        result.radiance += view * scattering(dot(point, sun) / radius, radius, columns, phase);
        result.columns += columns;
        start = end;
    }
    return result;
}

fn smith_visibility(cosine: f32, variance: f32) -> f32 {
    let a = cosine * inverseSqrt(max(1e-6, variance * (1.0 - cosine * cosine)));
    let a2 = a * a;
    return select((3.535 * a + 2.181 * a2) / (1.0 + 2.276 * a + 2.577 * a2), 1.0, a >= 1.6);
}

// The Gaussian Cox–Munk slope PDF divided by cos^4 converts slopes to
// microfacet projected area. Each sea state is normalized separately.
fn glitter(normal: vec3f, view: vec3f, light: vec3f, nv: f32, nl: f32, wind: f32) -> f32 {
    let half_vector = normalize(light + view);
    let nh = dot(normal, half_vector);
    if nh <= 0.0 { return 0.0; }
    let vh = clamp(dot(view, half_vector), 0.0, 1.0);
    let c2 = max(0.01, nh * nh);
    let slope2 = (1.0 - c2) / c2;
    let variance = 0.003 + 0.00365 * wind;
    if slope2 > 6.5 * variance { return 0.0; }
    let narrow = 0.28 * variance;
    let rough = exp(-slope2 / variance) / variance * smith_visibility(nv, variance) * smith_visibility(nl, variance);
    let narrow_lobe = exp(-slope2 / narrow) / narrow * smith_visibility(nv, narrow) * smith_visibility(nl, narrow);
    let distribution = mix(rough, narrow_lobe, 0.35) / (c2 * c2);
    // Unpolarized dielectric Fresnel for air–water (n = 1.333).
    let transmitted = sqrt(1.0 - (1.0 - vh * vh) / (1.333 * 1.333));
    let rs = (vh - 1.333 * transmitted) / (vh + 1.333 * transmitted);
    let rp = (1.333 * vh - transmitted) / (1.333 * vh + transmitted);
    let fresnel = 0.5 * (rs * rs + rp * rp);
    // Radiance is scaled by π throughout. The incident cosine cancels
    // the light cosine in the microfacet BRDF denominator.
    return distribution * fresnel / (4.0 * nv);
}

fn interface_fresnel(cosine: f32) -> f32 {
    let grazing = 1.0 - clamp(cosine, 0.0, 1.0);
    let squared = grazing * grazing;
    return 0.0204 + 0.9796 * squared * squared * grazing;
}

// Wind streaks change the local distribution only when the close-up can
// resolve them. The wind field has no preferred longitude or UV seam.
fn ocean_wind(point: vec3f) -> f32 {
    let proximity = 1.0 - smoothstep(0.13, 0.38, sqrt(frame.eye.w + 1.0) - 1.0);
    if proximity <= 0.0 { return 8.0; }
    let streaks = sin(dot(point, vec3f(254.0, -1320.0, 420.0)) + 1.2 * sin(point.z * 634.0));
    let gusts = sin(dot(point, vec3f(374.0, 164.0, -495.0)));
    return 8.0 + proximity * (1.6 * streaks * gusts + 0.6 * gusts);
}

fn tile_sample(uv: vec2f, level: i32, night: bool) -> vec4f {
    let page_rows = array<i32, 9>(0, 1, 3, 6, 11, 21, 41, 81, 161);
    let coordinate = vec2f(fract(uv.x), min(uv.y, 0.9999999)) * vec2f(1.25, 0.625)
        * f32(1u << u32(level));
    let address = vec2i(coordinate);
    let page = textureLoad(tile_pages, address + vec2i(0, page_rows[level] + select(0, 321, night)), 0);
    if page.r == 0.0 { return vec4f(0.0); }

    let slot = round(page.rg * 255.0) - vec2f(1.0, 0.0);
    let local = fract(coordinate);
    let texel = clamp(local * 512.0, vec2f(0.5), vec2f(511.5));
    var sample = textureSampleLevel(tile_atlas, column_sampler, (slot * 512.0 + texel) / vec2f(textureDimensions(tile_atlas)), 0.0);
    if page.b > 0.0 {
        let edges = u32(round(page.b * 255.0));
        let span = f32(1u << u32(level));
        let width = min(1.0, 1.25 * span - f32(address.x));
        let dx = min(select(1.0, local.x, (edges & 1u) != 0u), select(1.0, width - local.x, (edges & 2u) != 0u));
        let dy = min(select(1.0, local.y, (edges & 4u) != 0u), select(1.0, 1.0 - local.y, (edges & 8u) != 0u));
        sample.a *= smoothstep(0.0, 0.18, min(dx, dy));
    }
    sample.a *= page.a;
    return sample;
}

fn tile_over(front: vec4f, back: vec4f) -> vec4f {
    let weight = (1.0 - front.a) * back.a;
    let coverage = front.a + weight;
    return vec4f((front.rgb * front.a + back.rgb * weight) / max(coverage, 1e-5), coverage);
}

fn daily_sample(uv: vec2f) -> vec4f {
    let fine = i32(frame.imagery.y);
    let coarse = i32(frame.imagery.x);
    var sample = tile_sample(uv, fine, false);
    if sample.a < 1.0 && coarse != fine {
        sample = tile_over(sample, tile_sample(uv, coarse, false));
    }
    if sample.a < 1.0 && coarse != 2 && fine != 2 {
        sample = tile_over(sample, tile_sample(uv, 2, false));
    }
    if sample.a < 1.0 {
        sample = tile_over(sample, tile_sample(uv, 0, false));
    }
    return sample;
}

fn photo_sample(image: texture_2d<f32>, bounds: vec4f, angles: vec2f, centre: vec2f, core: f32, marked_footprint: bool) -> vec4f {
    let origin = vec2f(bounds.x, bounds.w);
    let span = vec2f(bounds.z - bounds.x, bounds.y - bounds.w);
    let uv = (angles - origin) / span;
    if any(uv <= vec2f(0.0)) || any(uv >= vec2f(1.0)) { return vec4f(0.0); }
    let focus = (centre - origin) / span;
    let offset = uv - focus;
    let reach = select(focus, 1.0 - focus, offset > vec2f(0.0));
    let inward = min(uv, 1.0 - uv);
    let weight = select(
        1.0 - smoothstep(core, 1.0, length(offset / max(reach, vec2f(1e-5)))),
        smoothstep(0.0, 0.025, min(inward.x, inward.y)), marked_footprint
    );
    if weight <= 0.0 { return vec4f(0.0); }
    return vec4f(textureSampleLevel(image, column_sampler, uv, 0.0).rgb, weight);
}

fn ground_photograph(angles: vec2f) -> vec4f {
    if frame.photo.x <= 0.0 { return vec4f(0.0); }
    let centre = 0.5 * (frame.photo_detail.xy + frame.photo_detail.zw);
    let paper = frame.photo.w >= 2.0;
    var detail = vec4f(0.0);
    if frame.photo.y > 0.0 {
        detail = photo_sample(ground_detail, frame.photo_detail, angles, centre, 0.74, paper && frame.photo.z < 0.5);
        detail.a *= frame.photo.y;
    }
    if detail.a < 1.0 && frame.photo.z > 0.0 {
        detail = tile_over(detail, photo_sample(ground_overview, frame.photo_overview, angles, centre, 0.34, paper));
    }
    detail.a *= frame.photo.x;
    return detail;
}

fn display_photo(sample: vec3f) -> vec3f {
    if frame.sun.w > 0.5 { return sample; }
    return display_srgb(sample);
}

fn photo_context_weight() -> f32 {
    let height = frame.eye.w * RADIUS_M / (sqrt(1.0 + frame.eye.w) + 1.0);
    return 1.0 - smoothstep(95000.0, 160000.0, height);
}

fn photo_exposure(up: vec3f) -> f32 {
    let elevation = dot(up, frame.sun.xyz);
    let illumination = mix(0.025, 1.0, smoothstep(-0.06, 0.54, elevation));
    return select(1.0, illumination, frame.photo.w == 1.0);
}

fn photograph_and_context(angles: vec2f, photo: vec4f) -> vec3f {
    if photo.a >= 0.999 { return photo.rgb; }
    let uv = vec2f(0.5 + angles.x / (2.0 * PI), 0.5 - angles.y / PI);
    let base = textureSampleLevel(day_map, earth_sampler, uv, 0.0).rgb;
    var context = base;
    if frame.imagery.w > 0.0 {
        let daily = daily_sample(uv);
        context = mix(base, daily.rgb, daily.a);
    }
    return mix(context, photo.rgb, photo.a);
}

fn photographed_display(point: vec3f, scale: vec3f) -> vec3f {
    let normal = normalize(point / scale);
    let w = length(normal.xy);
    let angles = vec2f(atan2(normal.y, normal.x + select(0.0, 1e-8, w < 1e-8)), atan2(normal.z, w));
    let photo = ground_photograph(angles);
    return display_photo(photograph_and_context(angles, photo) * photo_exposure(normal));
}

fn reflectance(point: vec3f, eye: vec3f, sun: vec3f, transmission: vec3f) -> vec3f {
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
    let terrain = normalize(normal + east * slope.x + north * slope.y);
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
        if water > 0.0 && sun_cosine > 0.0 {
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
    return direct + highlight + (diffuse + reflected_sky + city) * transmission;
}

fn display_srgb(value: vec3f) -> vec3f {
    return select(12.92 * value, 1.055 * pow(value, vec3f(1.0 / 2.4)) - 0.055, value > vec3f(0.0031308));
}

fn filmic(color: vec3f) -> vec3f {
    // Apply a filmic shoulder to luminance to keep atmospheric hue stable.
    let input_luma = dot(color, vec3f(0.2126, 0.7152, 0.0722));
    let exposure = mix(0.85, 1.37, smoothstep(0.022, 0.365, input_luma));
    let luma = input_luma * exposure;
    let response = (1.0 + 0.35 * luma) / (1.0 + luma * (1.0 + 0.35 * luma));
    let mapped = color * exposure * response;
    let grey = min(luma * response, 1.0);
    let peak = max(mapped.r, max(mapped.g, mapped.b));
    let chroma = clamp((1.0 - grey) / max(peak - grey, 1e-5), 0.0, 1.0);
    return mix(vec3f(grey), mapped, chroma);
}

fn encode_display(color: vec3f, pixel: vec2f) -> vec4f {
    let noise = fract(52.9829189 * fract(dot(floor(pixel), vec2f(0.06711056, 0.00583715))));
    let linear = filmic(color);
    let dither = (noise - 0.5) / 255.0;
    if frame.sun.w > 0.0 {
        // Linear-domain approximation of one display code value.
        return vec4f(clamp(linear + dither * 2.1 * sqrt(linear), vec3f(0.0), vec3f(1.0)), 1.0);
    }
    return vec4f(clamp(display_srgb(linear) + dither, vec3f(0.0), vec3f(1.0)), 1.0);
}

// Approximate the bending of a tangent ray in an exponential refractive
// atmosphere. Lower rays bend more, compressing the solar disc vertically.
fn solar_radiance(physical_ray: vec3f, pixel_angle: f32, separation: f32, tangent: vec3f, height: f32) -> vec3f {
    if separation > 0.028 || dot(physical_ray, frame.sun.xyz) <= 0.0 { return vec3f(0.0); }
    let bend = 0.0195 * exp(-height / 7400.0);
    let incoming = normalize(physical_ray - bend * tangent);
    let adjusted = length(cross(incoming, frame.sun.xyz));
    var disc = 1.0 - smoothstep(0.00465 - pixel_angle, 0.00465 + pixel_angle, adjusted);
    disc *= 0.52 + 0.48 * sqrt(max(0.0, 1.0 - pow(adjusted / 0.00465, 2.0)));
    return vec3f(13.0 * disc);
}

fn glare(separation: f32, sun: vec3f, physical_ray: vec3f) -> vec3f {
    if separation >= 0.060 || dot(physical_ray, frame.sun.xyz) <= 0.0 { return vec3f(0.0); }
    let side = length(cross(frame.eye.xyz, sun));
    let sunward = dot(frame.eye.xyz, sun) < 0.0;
    let height = (side - 1.0) * RADIUS_M;
    let visible = select(1.0, smoothstep(-20000.0, 16000.0, height), sunward);
    let tangent_depth = select(0.0, exp(-max(0.0, height) / 11500.0), sunward);
    let core = 2.0 / (1.0 + separation * separation / 0.000012);
    let wing_distance = separation * separation / 0.00036;
    let wings = 0.24 / ((1.0 + wing_distance) * (1.0 + wing_distance));
    let film_halo = core + wings;
    let skirt = 1.0 - smoothstep(0.014, 0.060, separation);
    return film_halo * skirt * visible * exp(-tangent_depth * vec3f(0.65, 4.0, 7.6));
}

@fragment fn fragment(in: Vertex) -> @location(0) vec4f {
    let ray = normalize(frame.forward.xyz + in.ndc.x * frame.right.xyz + in.ndc.y * frame.up.xyz);
    let scale = vec3f(1.0, 1.0, frame.right.w);
    let physical_ray = normalize(ray * scale);
    let sun_separation = length(cross(physical_ray, frame.sun.xyz));
    let pixel_angle = max(fwidth(sun_separation) * 0.5, 0.00001);
    let centre = -dot(frame.eye.xyz, ray);
    // Use the camera-relative ray's perpendicular distance instead of subtracting
    // two large squared distances at high altitude.
    let side = cross(frame.eye.xyz, ray);
    let side2 = dot(side, side);
    let ground = 1.0 - side2;
    let ground_pixel = max(1e-6, fwidth(ground));
    let sun = normalize(frame.sun.xyz / scale);
    let halo = glare(sun_separation, sun, physical_ray);
    let outer2 = frame.forward.w * frame.forward.w;
    if side2 >= outer2 || (centre < 0.0 && frame.eye.w + 1.0 >= outer2) {
        if sun_separation >= 0.060 || dot(physical_ray, frame.sun.xyz) <= 0.0 {
            return vec4f(0.0, 0.0, 0.0, 1.0);
        }
        let disc = solar_radiance(physical_ray, pixel_angle, sun_separation, vec3f(0.0), 100000.0);
        return encode_display(disc + halo, in.position.xy);
    }

    let shell = sqrt(outer2 - side2);
    let tangent_offset = cross(ray, side);
    let hit = ground >= 0.0 && centre > 0.0;
    let near = max(-centre, -shell);
    let far = select(shell, -sqrt(max(0.0, ground)), hit);
    if far <= near { return encode_display(halo, in.position.xy); }
    let point = tangent_offset + far * ray;
    var observed_weight = 0.0;
    if hit && frame.photo.y >= 0.0 {
        observed_weight = photo_context_weight();
    }
    if observed_weight >= 0.999 { return vec4f(photographed_display(point, scale), 1.0); }
    let angle = clamp(dot(ray, sun), -1.0, 1.0);
    let g = 0.80;
    let aerosol = 0.90 * 0.25 * (1.0 - g * g) / pow(1.0 + g * g - 2.0 * g * angle, 1.5)
        + 0.10 * 0.25 * (1.0 - 0.92 * 0.92) / pow(1.0 + 0.92 * 0.92 - 1.84 * angle, 1.5);
    let phase = vec2f(0.1875 * (1.0 + angle * angle), aerosol);
    let count = u32(frame.up.w);
    var path = Segment(vec3f(0.0), vec3f(0.0));

    let crosses_tangent = near < 0.0 && far > 0.0;
    // A tangent path crossing the solar shadow needs more than one source sample.
    if count <= 4u && (hit || angle < 0.85) {
        if crosses_tangent {
            path = integrate_low(near, 0.0, shell, tangent_offset, ray, sun, phase, path);
            path = integrate_low(0.0, far, shell, tangent_offset, ray, sun, phase, path);
        } else {
            path = integrate_low(near, far, shell, tangent_offset, ray, sun, phase, path);
        }
    } else if crosses_tangent {
        path = integrate(near, 0.0, tangent_offset, ray, sun, phase, path, count / 2u);
        path = integrate(0.0, far, tangent_offset, ray, sun, phase, path, count / 2u);
    } else {
        path = integrate(near, far, tangent_offset, ray, sun, phase, path, count);
    }

    let observer_sun = dot(frame.eye.xyz, sun) * inverseSqrt(frame.eye.w + 1.0);
    let night_exposure = 1.0 + 0.38 * (1.0 - smoothstep(-0.45, 0.10, observer_sun));
    let ground_haze = mix(0.73, 0.52, smoothstep(0.02, 0.38, ground));
    let forward_exposure = mix(select(0.78, ground_haze, hit), 2.8, smoothstep(0.78, 1.0, angle));
    // The effective RGB sensor bands overlap in the blue-green region.
    let scattered = path.radiance;
    let green = mix(scattered.g, max(scattered.g, scattered.b), 0.26);
    var color = forward_exposure * vec3f(scattered.r, green, scattered.b);
    if hit {
        let coverage = smoothstep(-0.5, 0.5, ground / ground_pixel);
        color += reflectance(point, -physical_ray, sun, transmit(path.columns)) * coverage;
    } else {
        let height = max(0.0, (sqrt(side2) - 1.0) * RADIUS_M);
        if height > 63000.0 {
            let night = 1.0 - smoothstep(-0.25, -0.08, dot(tangent_offset, sun));
            let band = (height - 90000.0) / 6500.0;
            color += night * exp(-0.5 * band * band) * vec3f(0.00026, 0.0012, 0.00040);
        }
        let tangent = normalize(tangent_offset * scale);
        let disc = solar_radiance(physical_ray, pixel_angle, sun_separation, tangent, height);
        color += disc * transmit(path.columns);
    }

    let display = encode_display(night_exposure * (color + halo), in.position.xy);
    if observed_weight <= 0.0 { return display; }
    return vec4f(mix(display.rgb, photographed_display(point, scale), observed_weight), display.a);
}
