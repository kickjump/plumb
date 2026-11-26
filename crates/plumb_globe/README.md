# Plumb globe

`Globe` submits one full-screen triangle into a single-sampled texture view on the host's wgpu device. From each pixel it intersects a WGS84 ellipsoid and its atmosphere analytically. Stars and visible overlays each add one instanced draw in the same pass. The host can skip all rendering while `needs_frame()` is false.

- `Position` converts between geodetic degrees and metres and Earth-centred, Earth-fixed Cartesian metres. `sun_direction` returns an apparent geocentric direction in that same frame from UTC Unix seconds.
- `Viewpoint` defines a nadir-relative orbit camera with heading, tilt and a vertical field of view. `Camera` consumes screen-pixel input, advances inertia and flights, and projects or picks geodetic coordinates. It rotates in ellipsoid-scaled space to preserve drag anchors exactly. The display projection inherits the WGS84 axis ratio of that space.
- `TextureSet` takes three equirectangular GPU views or tightly packed RGBA8 images. The day image has an sRGB view. Lights and material data have linear UNORM views. Longitude wraps at the antimeridian.
- `Quality::High` integrates fourteen view-path samples. `Quality::Low` integrates each half of a tangent path, or the single path to the ground, using tabulated optical columns and one lighting sample per segment away from the forward-scattering twilight limb. Both use the same Earth, ocean and atmosphere.
- `web::WebGlobe` attaches to a CSS-sized canvas, handles pointer and touch navigation, follows device-pixel-ratio changes and schedules animation frames on demand. The `webgl` feature adds a WebGL2 fallback. Textures are decoded by the browser.

## Dated satellite imagery

Call `Globe::enable_imagery` to allocate the atlas. For each camera or time update, call `imagery_requests`, abort the cancelled requests, and hand each response back with `finish_tile`. Supply the actual GIBS response headers and north-up RGBA8 texels decoded by the host. Request IDs distinguish a cancelled download from a later request for the same URL. `WebGlobe::enable_imagery` wires up the browser host automatically. Native snapshots use `--imagery` and `curl`, and cache up to 256 historical responses in the OS cache directory or under `XDG_CACHE_HOME`.

Daylight uses NASA GIBS true colour in geographic coordinates. NOAA-20 VIIRS supplies days starting January 2018, Suomi NPP VIIRS covers late November 2015 through early January 2018, and Terra MODIS supplies earlier days starting in February 2000. Dark or missing JPEG pixels use the previous day's observation when available. Blue Marble fills remaining gaps. Near-black detection can mistake an unusually dark valid pixel for a gap. Cloud cover is estimated from visible brightness and can confuse snow or a bright surface with cloud. At detected boundaries, overlap with the previous day feathers over seven source texels. Long, orbit-aligned colour steps within a daily tile are softened in a narrow band using existing nearby samples. This display filter is heuristic because GIBS does not include per-pass boundaries in the tile. The two observations can still show different clouds or illumination. Night zoom uses the 2012 or 2016 Black Marble composite, while the worldwide city-light map keeps lights visible at low zoom.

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

## Close-range places

Enable the layer with `Globe::enable_places`. Call `place_requests` on camera
updates and feed the responses to `finish_place_tile`. A Terrarium response
must be decoded to exact 256 × 256 RGBA8 with colour correction disabled.
Use `advance_places` with real elapsed seconds to animate date changes.
`set_place_comparison` colours versions added since a reference in green and
versions present only at the reference in orange. OSM edit dates describe the
source's record. Real construction and removal can predate these edits.
`place_coverage_at` reports the survey interval, estimated heights and
attribution at a point. The estimated count covers the retained scene.
Use `place_height_at` to inspect the height and estimate flag of an individual building.

`WebGlobe::enable_atlas` takes the complete base URL of your atlas service. It
routes the imagery, terrain and feature requests through that base. The demo
defaults to the local atlas on port 3101. Override the `atlas-base` meta tag
for a deployment or pass `?atlas=<URL>` for a local test. Select a place, choose
a date and UTC time, then choose a reference date to mark changes. Plain
keeps the imagery visible. Sketch substitutes a paper palette, roof-edge ink
and hatched shading. Change the style with `set_place_style`.

The local mesh samples adjacent Terrarium tiles at their shared boundaries.
At outer edges the elevation and overlay opacity taper to the analytic
ellipsoid. The layer fades between 32 and 5 km camera altitude. Scene-relative
ECEF vertex positions and camera transforms are prepared in double
precision before conversion to GPU floats. Directional depth shadows use the
same sun as the globe and include intervening terrain. Shadow accuracy is
limited by the raster footprint, feature heights, depth bias, and map
resolution. Copernicus GLO-30 is a surface model in orthometric metres with
structures and vegetation in some pixels. The globe treats its elevations as
local relief. The site is an approximation at all dates.

The additional persistent GPU allocation is bounded by 24 MiB for mesh
buffers, 8 MiB for the shadow texture and a viewport-sized depth attachment
(about 14 MiB at 2560 × 1440). These are separate from the existing satellite
imagery atlas. At most nine terrain tiles and nine feature tiles are held for
the active area. A missing or failed tile restores the analytic background
and is exposed separately in the coverage readout. Leaving the close-range
altitude band releases place tiles and their render resources. Native hosts
can check `wants_place_tile` after planning requests to cancel stale downloads
and call `retry_failed_place_tiles` to retry after a transient failure.

Comparison colours appear where both dates have completed surveys. In the
comparison view, hatch marks identify ground where one or both dates lack a
completed survey. The coverage readout reports each date separately.

Use `--atlas=http://127.0.0.1:3101/_leptoskit/services/atlas` with the native
snapshot example to stream all three tile layers through the service. Add
`--sketch` for the second look. The snapshot prints the place and imagery byte
counts before the timed renders.

### Dated photographs

The atlas supplies a north-up ground photograph and, when collected, a
wider cut-out from the same acquisition. Both the analytic globe and the
terrain mesh sample these images using WGS84 coordinates. The overview
feathers into the globe context. The detail sharpens the same photograph
on descent. The demo shows one local acquisition at a time and can outline
its footprint where it meets the globe context.

The readout gives the capture date and available time, source and credit,
native and displayed resolution, cut-out cloud cover, and distance from
the investigation minute. Earlier and later capture controls keep the
investigation minute fixed. The source control switches between a dated
capture and a sharper mosaic with a published date range. Uncertain dates
stay uncertain and are never rounded to a day. The local globe fades to
daylight from its own imagery as the cut-out enters view. Where the cut-out
has a flight day, the globe requests context imagery for that day, with the
usual source fallback. Selected-minute light applies the same estimated
exposure to both and shows predicted shadows with cyan hatching. The
photograph retains its own shadows in both modes. With a photograph loaded,
roof geometry samples it at the footprint and each wall uses one roof tone.
Amber hatching identifies estimated heights. Sketch retains its paper lighting.

In a photographed area the minimum camera height above the sampled terrain
is 64 delivered detail pixels. When the surface rises sharply within the
centre of view, the minimum increases with local relief. Closer views of steep
slopes need both a finer elevation model and a sharper orthophoto.

Native hosts can discover captures with `ground_catalogue_url`, validate
their manifests, pick a capture with `closest_ground_capture`, and provide
decoded photos through `Globe::set_ground_photo`. `WebGlobe::ground_readout`,
`step_ground_photo`, `prefer_ground_mosaic` and `set_ground_lighting` expose
those controls to web hosts. The browser uses its JPEG decoder and checks byte counts and image
dimensions before decode.

`Globe::enable_compact_imagery` fixes the GIBS cache at 16 MiB plus its page
table. This is the layout used by `WebGlobe::enable_atlas` and by the native
snapshot with photographs enabled. The compact fallback textures are at
most 1024 pixels along their longest edge. The two local photo textures
take at most 11.25 MiB with dimensions capped at 1536 and 768.

Append `--capture-at=RFC3339` to pick the photograph nearest another date
without changing the simulated UTC time. Use `--mosaic` to prefer the aerial
mosaic, `--computed-shadows` to show the cyan markings and `--no-ground` to
capture the older imagery path.
