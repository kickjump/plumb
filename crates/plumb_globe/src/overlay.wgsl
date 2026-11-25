@group(0) @binding(0) var<uniform> view: vec4f; // viewport width, height, sRGB target, unused

struct Instance {
    @location(0) line: vec4f,
    @location(1) neighbours: vec4f,
    @location(2) metrics: vec4f,
    @location(3) style: vec4f,
    @location(4) adjacent: vec4f,
    @location(5) core: vec4f,
    @location(6) casing: vec4f,
}

struct Raster {
    @builtin(position) position: vec4f,
    @location(0) @interpolate(flat) line: vec4f,
    @location(1) @interpolate(flat) neighbours: vec4f,
    @location(2) @interpolate(flat) metrics: vec4f,
    @location(3) @interpolate(flat) style: vec4f,
    @location(4) @interpolate(flat) adjacent: vec4f,
    @location(5) @interpolate(flat) core: vec4f,
    @location(6) @interpolate(flat) casing: vec4f,
}

@vertex fn vertex(instance: Instance, @builtin(vertex_index) corner: u32) -> Raster {
    let vector = instance.line.zw - instance.line.xy;
    let len2 = dot(vector, vector);
    let direction = select(vec2f(1.0, 0.0), vector * inverseSqrt(max(len2, 1e-12)), len2 > 1e-12);
    let normal = vec2f(-direction.y, direction.x);
    let end = (corner & 1u) != 0u;
    let side = select(-1.0, 1.0, (corner & 2u) != 0u);
    let reach = instance.style.y + 1.0;
    let pixel = select(instance.line.xy, instance.line.zw, end)
        + reach * (direction * select(-1.0, 1.0, end) + normal * side);
    let ndc = (2.0 * pixel / view.xy - 1.0) * vec2f(1.0, -1.0);
    return Raster(vec4f(ndc, 0.0, 1.0), instance.line, instance.neighbours,
        instance.metrics, instance.style, instance.adjacent, instance.core, instance.casing);
}

fn segment_parameter(delta: vec2f, vector: vec2f) -> f32 {
    return clamp(dot(delta, vector) / max(1e-12, dot(vector, vector)), 0.0, 1.0);
}

fn screen_fraction(s: f32, metrics: vec4f) -> f32 {
    let f = (s - metrics.x) / metrics.y;
    return f / (metrics.z + f * (1.0 - metrics.z));
}

fn dash_parameter(t: f32, metrics: vec4f, dash: vec2f) -> f32 {
    let s = metrics.x + metrics.y * (t * metrics.z / mix(1.0, metrics.z, t));
    let phase = dash_offset(s, dash.y);
    if phase <= dash.x { return t; }
    let lower = s - (phase - dash.x);
    let upper = s + (dash.y - phase);
    let a = select(-1e10, screen_fraction(lower, metrics), lower >= metrics.x);
    let b = select(1e10, screen_fraction(upper, metrics), upper <= metrics.x + metrics.y);
    return select(b, a, t - a <= b - t);
}

fn dash_offset(s: f32, period: f32) -> f32 {
    return s - period * floor(s / period);
}

fn distance_sq(pixel: vec2f, a: vec2f, b: vec2f, metrics: vec4f, dash: vec2f) -> f32 {
    let delta = pixel - a;
    let vector = b - a;
    var t = segment_parameter(delta, vector);
    if dash.y > 0.0 && metrics.y > 0.0 {
        t = dash_parameter(t, metrics, dash);
        if t < 0.0 || t > 1.0 { return 1e20; }
    }
    let offset = delta - t * vector;
    return dot(offset, offset);
}

fn target_colour(rgb: vec3f) -> vec3f {
    if view.z == 0.0 { return rgb; }
    return select(rgb / 12.92, pow((rgb + 0.055) / 1.055, vec3f(2.4)), rgb > vec3f(0.04045));
}

@fragment fn fragment(in: Raster) -> @location(0) vec4f {
    let pixel = in.position.xy;
    let a = in.line.xy;
    let b = in.line.zw;
    let vector = b - a;
    let delta = pixel - a;
    let dash = in.style.zw;
    let d2 = distance_sq(pixel, a, b, in.metrics, dash);
    if d2 > (in.style.y + 0.5) * (in.style.y + 0.5) { discard; }

    // Each join belongs to the closest painted segment. Resolve ties in
    // drawing order so casing and edge coverage blend exactly once.
    let prev = in.neighbours.xy;
    let next = in.neighbours.zw;
    if any(prev != a) {
        var metrics = vec4f(0.0);
        if dash.y > 0.0 {
            metrics = vec4f(dash_offset(in.metrics.x - in.adjacent.x, dash.y), in.adjacent.xy, 0.0);
        }
        if distance_sq(pixel, prev, a, metrics, dash) <= d2 { discard; }
    }
    if any(next != b) {
        var metrics = vec4f(0.0);
        if dash.y > 0.0 {
            metrics = vec4f(dash_offset(in.metrics.x + in.metrics.y, dash.y), in.adjacent.zw, 0.0);
        }
        if distance_sq(pixel, b, next, metrics, dash) < d2 { discard; }
    }

    var distance = sqrt(d2);
    let flags = u32(in.metrics.w);
    if flags != 0u {
        let len = max(length(vector), 1e-6);
        let along = dot(delta, vector) / len;
        if (flags & 1u) != 0u {
            distance = max(distance, in.style.y - along);
        }
        if (flags & 2u) != 0u {
            distance = max(distance, in.style.y + along - len);
        }
    }
    let outer = clamp(in.style.y + 0.5 - distance, 0.0, 1.0);
    let inner = clamp(in.style.x + 0.5 - sqrt(d2), 0.0, 1.0);
    let core = min(inner, outer) * in.core.a;
    let casing = (outer - core) * in.casing.a;
    let rgb = core * target_colour(in.core.rgb) + casing * target_colour(in.casing.rgb);
    return vec4f(rgb, core + casing);
}
