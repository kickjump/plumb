# Plumb globe

`Globe` submits one full-screen triangle into a single-sampled texture view on the host's wgpu device. From each pixel it intersects a WGS84 ellipsoid and its atmosphere analytically. Stars and visible overlays each add one instanced draw in the same pass. The host can skip all rendering while `needs_frame()` is false.

- `Position` converts between geodetic degrees and metres and Earth-centred, Earth-fixed Cartesian metres. `sun_direction` returns an apparent geocentric direction in that same frame from UTC Unix seconds.
- `Viewpoint` defines a nadir-relative orbit camera with heading, tilt and a vertical field of view. `Camera` consumes screen-pixel input, advances inertia and flights, and projects or picks geodetic coordinates. It rotates in ellipsoid-scaled space to preserve drag anchors exactly. The display projection inherits the WGS84 axis ratio of that space.
- `TextureSet` takes three equirectangular GPU views or tightly packed RGBA8 images. The day image has an sRGB view. Lights and material data have linear UNORM views. Longitude wraps at the antimeridian.
- `Quality::High` integrates fourteen view-path samples. `Quality::Low` integrates each half of a tangent path, or the single path to the ground, using tabulated optical columns and one lighting sample per segment away from the forward-scattering twilight limb. Both use the same Earth, ocean and atmosphere.
- `web::WebGlobe` attaches to a CSS-sized canvas, handles pointer and touch navigation, follows device-pixel-ratio changes and schedules animation frames on demand. The `webgl` feature adds a WebGL2 fallback. Textures are decoded by the browser.

## Lighting

Water uses a mixture of normalized wave-slope distributions with a nominal 8 m/s wind, air–water Fresnel reflectance and Smith masking. At low altitude, the wind varies over the surface to reveal streaks in the highlight. Blue water-leaving radiance and reflected sky fill out the ocean away from the specular point. The historical day map contributes shallow-water and sediment colour. [Cox and Munk](https://doi.org/10.1364/JOSA.44.000838).

At startup, the CPU tabulates solar transmission, integrated optical columns, and higher-order scattering in a 128 × 288 RGBA8 atlas. It uses Rayleigh extinction, a two-scale aerosol profile, and an ozone layer centred at 25 km. The 32 × 32 higher-order table uses direction-averaged scattering and a geometric series. The shader bilinearly filters square-root-encoded transmission and scattering and logarithmic optical columns. WebGL2 uses the same UNORM texture, with no compute or floating-point target requirements. A tangent-refraction approximation compresses the low solar disc, and an angular point-spread function supplies glare. [Hillaire's local isotropic approximation](https://doi.org/10.1111/cgf.14050).

`Globe::set_star_catalogue` and `WebGlobe::load_stars` take the 54,576-byte asset produced by `cargo xtask assets`. Mean precession and Greenwich sidereal time rotate the catalogue directions from J2000 into Earth-fixed coordinates. Visual magnitude determines flux and B−V determines tint. When the illuminated Earth fills the view, the exposure hides stars, as it does in the full-disc EPIC photographs. A dark view lifts city lights and reveals stars and a faint airglow band. Stellar positions use mean coordinates with proper motion, nutation and aberration omitted. [EPIC First Light](https://epic.gsfc.nasa.gov/galleries/2015/first_light).

## Draw overlays

- Use `Globe::set_path`, `set_ring`, and `set_dot` with application-assigned IDs. An ID is unique across the three shapes. Change one trajectory with `set_path_points` or `set_path_reveal`. Use `remove_overlay` or `clear_overlays` to remove geometry.
- `Path` samples the short great circle with linearly interpolated altitude. Reveal follows path length, or time when every vertex has a strictly increasing timestamp. An optional head dot follows the same reveal. Dashes use metres along the original path, while stroke widths are constant in pixels. `Ring` uses WGS84 surface distances from its centre.
- Use `pick_overlay` for the closest visible stroke within a pixel radius. Use `Camera::set_insets` to move the projection centre into the uncovered viewport and `frame_positions` to fit a group. A position beyond the visible hemisphere remains occluded.
- `WebGlobe` exposes the same overlay and framing operations in CSS pixels. To anchor an app-owned element, give it absolute positioning at the canvas's origin and pass it to `set_anchor`. Choose centred or above-point alignment and an optional CSS-pixel offset. The host writes a transform only when the element moves and hides it outside the viewport or behind Earth. The app controls the label's content and stacking.

## Render a snapshot

From the workspace root, with a compatible native adapter:

```sh
cargo xtask assets
cargo run --release -p plumb_globe --example snapshot -- \
  /tmp/earth.png 18 -35 15500 2024-03-20T15:00:00Z 1920 1080 high
```

The positional arguments are output path, latitude and longitude in degrees, altitude in kilometres, RFC 3339 time, width, height and quality. Append heading, tilt and vertical field of view in degrees as needed. Append `--scene=ascent`, `--scene=orbit`, `--scene=ring`, or `--scene=glint` to add illustrative overlays.

In place of the output path, pass `bench` for three 240-frame runs, each after a 30-frame warmup. Add `--scene=stress` to compare Earth alone with 10,000 path vertices and 200 dots while the camera moves. The timer waits for the queue to finish and excludes image decoding, pipeline startup and readback.

## Try the browser demo

After generating the textures, run `trunk serve` from `crates/plumb_globe_demo`. Add `--features webgl` to include the fallback. Use a recent Trunk and Binaryen, with the wasm-bindgen CLI version matching the workspace lockfile. If the shell exports `NO_COLOR=1`, invoke Trunk with `env -u NO_COLOR trunk serve`.

The day and night maps are historical composites. UTC drives the sun and shadow geometry. See [imagery attribution](ATTRIBUTION.md) for sources.
