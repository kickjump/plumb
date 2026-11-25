struct Sky {
    eye: vec4f,
    forward: vec4f,
    right: vec4f,
    up: vec4f,
    rotation: vec4f,
    pixel: vec4f,
    offset: vec4f,
}

@group(0) @binding(0) var<uniform> sky: Sky;

struct Star {
    @builtin(position) position: vec4f,
    @location(0) ndc: vec2f,
    @location(1) offset: vec2f,
    @location(2) light: vec3f,
}

@vertex fn vertex(
    @builtin(vertex_index) index: u32,
    @location(0) direction: vec3f,
    @location(1) light: vec3f,
) -> Star {
    let q = sky.rotation;
    let t = 2.0 * cross(q.xyz, direction);
    let ray = (direction + q.w * t + cross(q.xyz, t)) / vec3f(1.0, 1.0, sky.eye.w);
    let depth = dot(ray, sky.forward.xyz);
    if depth <= 0.0 || light.g * sky.forward.w < 0.00055 {
        return Star(vec4f(2.0, 2.0, 0.0, 1.0), vec2f(0.0), vec2f(0.0), vec3f(0.0));
    }

    let centre = vec2f(
        dot(ray, sky.right.xyz) / dot(sky.right.xyz, sky.right.xyz),
        dot(ray, sky.up.xyz) / dot(sky.up.xyz, sky.up.xyz),
    ) / depth;
    let corner = vec2f(f32((0x32u >> index) & 1u), f32((0x2cu >> index) & 1u)) * 2.0 - 1.0;
    let offset = corner * 2.25;
    let ndc = centre + sky.offset.xy + offset * sky.pixel.xy;
    return Star(vec4f(ndc, 0.0, 1.0), ndc, offset, light * sky.forward.w);
}

@fragment fn fragment(star: Star) -> @location(0) vec4f {
    let ndc = star.ndc - sky.offset.xy;
    let ray = normalize(sky.forward.xyz + ndc.x * sky.right.xyz + ndc.y * sky.up.xyz);
    let side = cross(sky.eye.xyz, ray);
    let visibility = select(1.0, smoothstep(1.0, 1.006, dot(side, side)), dot(ray, sky.eye.xyz) < 0.0);
    let falloff = exp(-1.75 * dot(star.offset, star.offset));
    let linear = star.light * visibility * falloff;
    let encoded = select(12.92 * linear, 1.055 * pow(linear, vec3f(1.0 / 2.4)) - 0.055, linear > vec3f(0.0031308));
    return vec4f(select(encoded, linear, sky.pixel.z > 0.0), 1.0);
}
