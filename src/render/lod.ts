/**
 * How much of the forest to draw. A wide shot frames every tree at once, which is
 * millions of triangles, while each tree is only a pixel or two tall. Below
 * `FOREST_MESH_MIN_PX` the ground shader's scrub already carries the vegetation,
 * so the cone meshes are left out.
 */
export const FOREST_MESH_MIN_PX = 3;

const FOREST_SCALE_DISTANCE_M = 7000;
const FOREST_SCALE_MAX = 4;

/** Groves stay readable as the camera pulls back, up to a cap. */
export function forestScale(distanceM: number): number {
  return Math.min(Math.max(distanceM / FOREST_SCALE_DISTANCE_M, 1), FOREST_SCALE_MAX);
}

/** On-screen height of a vertical length `metres` tall, `distanceM` from the camera. */
export function projectedPixels(viewportHeight: number, fovDeg: number, distanceM: number, metres: number): number {
  if (!(viewportHeight > 0) || !(distanceM > 0) || !(metres > 0) || !(fovDeg > 0)) return 0;
  const focal = viewportHeight / (2 * Math.tan(((fovDeg / 2) * Math.PI) / 180));
  return (metres * focal) / distanceM;
}

/** True when the instanced trees are tall enough on screen to be worth rasterising. */
export function showForestMesh(pixels: number): boolean {
  return pixels >= FOREST_MESH_MIN_PX;
}
