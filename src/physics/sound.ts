/** Speed of sound in dry air at `temperatureC`, in metres per second. */
export function speedOfSound(temperatureC: number): number {
  return 331.3 * Math.sqrt(1 + temperatureC / 273.15);
}

/** Distance band implied by a flash-to-bang delay seen on camera. */
export interface SoundRange {
  readonly radius: number;
  /** Half-width of the band, in metres. */
  readonly uncertainty: number;
  readonly speed: number;
}

/**
 * Light arrives effectively instantly, so the gap between seeing a flash and
 * hearing the bang is the sound's travel time. `delayUncertaintyS` should cover
 * frame quantisation (±1 frame) plus any audio/video sync drift in the clip.
 */
export function soundRange(delayS: number, delayUncertaintyS: number, temperatureC: number): SoundRange {
  const speed = speedOfSound(temperatureC);
  return { radius: delayS * speed, uncertainty: delayUncertaintyS * speed, speed };
}
