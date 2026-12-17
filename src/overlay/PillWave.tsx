import React from "react";
export const WAVE_BARS = 13;
const WAVE_INPUT_BINS = 16;
// Solid 3px round strokes on a 6px pitch. Centres sit on whole pixels, so on
// Retina every stroke edge lands on a device pixel and stays crisp.
const WAVE_STROKE = 3;
const WAVE_PITCH = 6;
const WAVE_VIEW_WIDTH = (WAVE_BARS - 1) * WAVE_PITCH + WAVE_STROKE * 2;
const WAVE_VIEW_HEIGHT = 22;
export const WAVE_CENTER = WAVE_VIEW_HEIGHT / 2;
export const RESTING_HEIGHT = 0.01; // Round caps alone draw the resting dot.
export const MAX_HEIGHT = WAVE_VIEW_HEIGHT - 2 - WAVE_STROKE; // 20px including caps.
// Pitch reads outward from the center: voiced pitch and vowels in the middle,
// consonants (s, sh, f) at the ends, alternating sides so both halves move.
const WAVE_BAND_ORDER = [12, 10, 8, 6, 4, 2, 0, 1, 3, 5, 7, 9, 11];
// Bell taper: loud speech forms a lens that echoes the capsule around it
// (concentric shapes) instead of a flat-topped block. The ends keep over half
// the center's reach so consonants register rather than being flattened.
const WAVE_PROFILE = Array.from({ length: WAVE_BARS }, (_, i) => {
  const middle = (WAVE_BARS - 1) / 2;
  const offset = Math.abs(i - middle) / middle;
  return 0.55 + 0.45 * Math.cos((offset * Math.PI) / 2) ** 1.6;
});

export function updateTargets(payload: number[], targets: Float32Array) {
  // The backend normalises every band against its own recent peak, so
  // ordinary speech already spans 0-1 in each band. A third of each
  // stroke follows overall loudness (the cluster breathes with the
  // voice); the rest is that stroke's own band.
  let peak = 0;
  let power = 0;
  for (let bin = 0; bin < WAVE_INPUT_BINS; bin++) {
    const value = Math.max(0, Math.min(1, payload[bin] || 0));
    peak = Math.max(peak, value);
    power += value * value;
  }
  const envelope = 0.65 * peak + 0.35 * Math.sqrt(power / WAVE_INPUT_BINS);
  let changed = false;
  for (let i = 0; i < WAVE_BARS; i++) {
    const band = WAVE_BAND_ORDER[i];
    const start = (band * WAVE_INPUT_BINS) / WAVE_BARS;
    const end = ((band + 1) * WAVE_INPUT_BINS) / WAVE_BARS;
    let weighted = 0;
    for (let bin = Math.floor(start); bin < Math.ceil(end); bin++) {
      weighted +=
        (payload[bin] || 0) * (Math.min(end, bin + 1) - Math.max(start, bin));
    }
    const detail = Math.max(0, Math.min(1, weighted / (end - start)));
    const level = (0.35 * envelope + 0.65 * detail) * WAVE_PROFILE[i];
    const height = RESTING_HEIGHT + level * (MAX_HEIGHT - RESTING_HEIGHT);
    if (Math.abs(height - targets[i]) > 0.001) changed = true;
    targets[i] = height;
  }
  return changed;
}

export function PillWave({
  linesRef,
  working,
  captureReady,
}: {
  linesRef: React.MutableRefObject<(SVGLineElement | null)[]>;
  working: boolean;
  captureReady: boolean;
}) {
  return (
    <svg
      className={`swave ${working ? "working" : captureReady ? "ready" : "arming"}`}
      viewBox={`0 0 ${WAVE_VIEW_WIDTH} ${WAVE_VIEW_HEIGHT}`}
      width={WAVE_VIEW_WIDTH}
      height={WAVE_VIEW_HEIGHT}
      aria-hidden="true"
    >
      {Array.from({ length: WAVE_BARS }, (_, i) => (
        <line
          key={i}
          ref={(line) => {
            linesRef.current[i] = line;
          }}
          x1={WAVE_STROKE + i * WAVE_PITCH}
          x2={WAVE_STROKE + i * WAVE_PITCH}
          y1={WAVE_CENTER - RESTING_HEIGHT / 2}
          y2={WAVE_CENTER + RESTING_HEIGHT / 2}
          style={{ animationDelay: `${i * 45}ms` }}
        />
      ))}
    </svg>
  );
}
