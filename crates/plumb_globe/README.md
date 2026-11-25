# Plumb globe

`Globe` submits one full-screen triangle into a single-sampled texture view on the host's wgpu device. From each pixel it intersects a WGS84 ellipsoid and its atmosphere analytically. Stars and visible overlays each add one instanced draw in the same pass. The host can skip all rendering while `needs_frame()` is false.

- `Position` converts between geodetic degrees and metres and Earth-centred, Earth-fixed Cartesian metres. `sun_direction` returns an apparent geocentric direction in that same frame from UTC Unix seconds.
- `Viewpoint` defines a nadir-relative orbit camera with heading, tilt and a vertical field of view. `Camera` consumes screen-pixel input, advances inertia and flights, and projects or picks geodetic coordinates. It rotates in ellipsoid-scaled space to preserve drag anchors exactly. The display projection inherits the WGS84 axis ratio of that space.
- `TextureSet` takes three equirectangular GPU views or tightly packed RGBA8 images. The day image has an sRGB view. Lights and material data have linear UNORM views. Longitude wraps at the antimeridian.
- `Quality::High` integrates fourteen view-path samples. `Quality::Low` integrates each half of a tangent path, or the single path to the ground, using tabulated optical columns and one lighting sample per segment away from the forward-scattering twilight limb. Both use the same Earth, ocean and atmosphere.
- `web::WebGlobe` attaches to a CSS-sized canvas, handles pointer and touch navigation, follows device-pixel-ratio changes and schedules animation frames on demand. The `webgl` feature adds a WebGL2 fallback. Textures are decoded by the browser.

## Dated satellite imagery

Call `Globe::enable_imagery` to allocate the atlas. For each camera or time update, call `imagery_requests`, abort the cancelled requests, and hand each response back with `finish_tile`. Supply the actual GIBS response headers and north-up RGBA8 texels decoded by the host. Request IDs distinguish a cancelled download from a later request for the same URL. `WebGlobe::enable_imagery` wires up the browser host automatically. Native snapshots use `--imagery` and `curl`, and cache up to 256 historical responses in the OS cache directory or under `XDG_CACHE_HOME`.

Daylight uses NASA GIBS true colour in geographic coordinates. NOAA-20 VIIRS supplies days starting January 2018, Suomi NPP VIIRS covers late November 2015 through early January 2018, and Terra MODIS supplies earlier days starting in February 2000. Dark or missing JPEG pixels use the previous day's observation when available. Blue Marble fills remaining gaps. Near-black detection can mistake an unusually dark valid pixel for a gap. Cloud cover is estimated from visible brightness and can confuse snow or a bright surface with cloud. The previous day's cloud patterns and seams between satellite swaths can remain visible. Night zoom uses the 2012 or 2016 Black Marble composite, while the worldwide city-light map keeps lights visible at low zoom.

`Globe::imagery_at` and `WebGlobe::imagery_at` report the primary contributor at a WGS84 position, including the actual dataset identifier, UTC mosaic or composite date, and matrix level. `WebGlobe::centre_imagery` samples the map at the canvas centre. During a fade or near a filtered edge, multiple sources can contribute to a pixel. Each daily mosaic combines local satellite overpasses across a UTC date. The timestamp drives solar illumination.

The 512-pixel geographic tiles occupy one 4096 × 4096 RGBA8 sRGB atlas with a 320 × 482 RGBA8 page table. High and Low both cap imagery GPU storage at 64.59 MiB. High requests up to 64 active tiles and Low requests up to 40. Inactive tiles are evicted by least recent use. The renderer starts with the global 0 and 2 matrices, then requests a regional footprint at the resolution of the projected pixels. The shader falls through coarser levels when a fine tile is missing, and feathers tile edges into available lower-resolution coverage. The web host fades in uploads, limits downloads to six and queues one tile upload per frame. Draws sample two additional ordinary 2D textures in the same fullscreen pass. The finest day tiles are approximately 250 m at the equator. [NASA GIBS WMTS documentation](https://nasa-gibs.github.io/gibs-api-docs/access-basics/).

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

Use `--imagery` to populate the atlas before rendering or timing. The example reports bytes downloaded and the primary source beneath the camera.

### Compare with EPIC

Render a north-up disc matching the EPIC centroid and spacecraft distance, before and after the change. With the fallback assets installed, register both to the same photograph and write a three-panel PNG in photo, before and after order.

```sh
cargo run --release -p plumb_globe --example compare -- \
  epic.png before.png after.png 18.947754 -82.302246 1468311.284 0.62185 comparison.png
```

The comparison fits the photograph and baseline disc, uses the same registration for both renders, and samples alternate pixels. It converts displayed sRGB colours to CIE Lab under D65. It reports mean CIEDE2000 for the disc, the outer 8% ring, and conservative clear-ocean, clear-land and cloud masks. The masks use the photograph's luminance and colour and the renderer's geographic ocean mask. Whole-disc luminance percentiles are relative linear Y. Differences include local overpass time, cloud parallax, sensor response, and display processing. [EPIC imagery processing](https://epic.gsfc.nasa.gov/about), [CIEDE2000 implementation notes](https://hajim.rochester.edu/ece/sites/gsharma/papers/CIEDE2000CRNAFeb05.pdf).

## Try the browser demo

After generating the textures, run `trunk serve` from `crates/plumb_globe_demo`. Add `--features webgl` to include the fallback. Use a recent Trunk and Binaryen, with the wasm-bindgen CLI version matching the workspace lockfile. If the shell exports `NO_COLOR=1`, invoke Trunk with `env -u NO_COLOR trunk serve`.

The date control chooses the UTC mosaic and the readout identifies the primary imagery at the centre of the view. See [imagery attribution](ATTRIBUTION.md) for sources.
