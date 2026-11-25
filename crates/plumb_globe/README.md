# Plumb globe

`Globe` submits one full-screen triangle into a single-sampled texture view on the host's wgpu device. From each pixel it intersects a WGS84 ellipsoid and its atmosphere analytically. The host can skip all rendering while `needs_frame()` is false.

- `Position` converts between geodetic degrees and metres and Earth-centred, Earth-fixed Cartesian metres. `sun_direction` returns an apparent geocentric direction in that same frame from UTC Unix seconds.
- `Viewpoint` defines a nadir-relative orbit camera with heading, tilt and a vertical field of view. `Camera` consumes screen-pixel input, advances inertia and flights, and projects or picks geodetic coordinates. It rotates in ellipsoid-scaled space to preserve drag anchors exactly. The display projection inherits the WGS84 axis ratio of that space.
- `TextureSet` takes three equirectangular GPU views or tightly packed RGBA8 images. The day image has an sRGB view. Lights and material data have linear UNORM views. Longitude wraps at the antimeridian.
- `Quality::High` takes fourteen atmospheric samples and uses Beckmann microfacets for water. `Quality::Low` takes four samples and uses a cheaper water lobe. Both modes use lookup columns for solar transmittance and render to standard 8-bit targets.
- `web::WebGlobe` attaches to a CSS-sized canvas, handles pointer and touch navigation, follows device-pixel-ratio changes and schedules animation frames on demand. The `webgl` feature adds a WebGL2 fallback. Textures are decoded by the browser.

## Render a snapshot

From the workspace root, with a compatible native adapter:

```sh
cargo xtask assets
cargo run --release -p plumb_globe --example snapshot -- \
  /tmp/earth.png 18 -35 15500 2024-03-20T15:00:00Z 1920 1080 high
```

The positional arguments are output path, latitude and longitude in degrees, altitude in kilometres, RFC 3339 time, width, height and quality. Append heading, tilt and vertical field of view in degrees as needed. In place of the output path, pass `bench` for a 30-frame warmup and 240 timed submissions. The timer waits for the queue to finish and excludes image decoding, pipeline startup and readback.

## Try the browser demo

After generating the textures, run `trunk serve` from `crates/plumb_globe_demo`. Add `--features webgl` to include the fallback. Use a recent Trunk and Binaryen, with the wasm-bindgen CLI version matching the workspace lockfile. If the shell exports `NO_COLOR=1`, invoke Trunk with `env -u NO_COLOR trunk serve`.

The day and night maps are historical composites. UTC drives the sun and shadow geometry. See [imagery attribution](ATTRIBUTION.md) for sources.
