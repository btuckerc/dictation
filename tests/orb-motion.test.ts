import { expect, test } from "bun:test";
import {
  ORB_SHAPES,
  OrbMotion,
  type OrbFrame,
  type OrbShape,
  mouthDrive,
  mouthOnset,
  mouthRearmed,
  rubberBand,
  shapeDistance,
} from "../src/overlay/orb/orbMotion";

test("mouth loudness is ordered and bounded from silence to saturation", () => {
  expect(mouthDrive(0, 0, 0, 0)).toBe(0);
  let previous = 0;
  for (let i = 0; i <= 100; i++) {
    const x = i / 100;
    const next = mouthDrive(x, x, x, x);
    expect(next).toBeGreaterThanOrEqual(previous);
    expect(next).toBeLessThanOrEqual(1);
    previous = next;
  }
  expect(previous).toBe(1);
});

test("sustained voice and band jitter do not count as syllables", () => {
  for (let i = 0; i < 60; i++) {
    expect(mouthOnset(0.6 + 0.018 * Math.sin(i), 0.6, true, 1000)).toBe(0);
  }
  expect(mouthOnset(0.06, 0, true, 1000)).toBe(0);
});

test("a fresh rise triggers once, guarded by hysteresis and refractory time", () => {
  expect(mouthOnset(0.7, 0.3, true, 200)).toBeGreaterThan(0);
  expect(mouthOnset(0.7, 0.3, false, 200)).toBe(0);
  expect(mouthOnset(0.7, 0.3, true, 80)).toBe(0);
  expect(mouthRearmed(0.7, 0.3)).toBe(false);
  expect(mouthRearmed(0.35, 0.45)).toBe(true);
});

const shownState = {
  visible: true,
  ready: true,
  working: false,
  processing: false,
  reducedMotion: false,
};

const height = (f: OrbFrame) => Math.max(...f.trace.map(Math.abs));

test("Prism brightens and bends on speech, then settles in a pause", () => {
  const motion = new OrbMotion();
  motion.setSpeakingMode("prism", 0);
  motion.setState(shownState, 0);
  const idle = { ...motion.step(16, 0) };
  let widest = 0;
  let brightest = 0;
  let t = 16;
  for (; t < 600; t += 16) {
    if (t % 32 === 0) motion.setLevels(new Array(16).fill(0.7), t);
    const f = motion.step(16, t);
    widest = Math.max(widest, height(f));
    brightest = Math.max(brightest, f.radiance);
  }
  expect(widest).toBeGreaterThan(0.2);
  // Displacement stays inside the drop: the lens half-height is 1.
  expect(widest).toBeLessThan(0.5);
  expect(brightest).toBeGreaterThan(idle.radiance + 0.3);
  const steady = motion.current.trace.slice();
  // A sustained sound must not drive a repeating animation.
  for (; t < 1450; t += 16) {
    motion.setLevels(Array(16).fill(0.7), t);
    motion.step(16, t);
  }
  steady.forEach((y, i) => expect(motion.current.trace[i]).toBeCloseTo(y, 3));
  for (; t < 2450; t += 16) {
    if (t % 32 === 0) motion.setLevels(new Array(16).fill(0), t);
    motion.step(16, t);
  }
  const rest = motion.current;
  expect(height(rest)).toBeLessThan(0.01);
  expect(rest.radiance).toBeLessThan(0.3);
  expect(rest.mouthMix).toBe(1);
});

test("reduced motion meters speech without drift, bounce or a tug", () => {
  const motion = new OrbMotion();
  motion.setSpeakingMode("prism", 0);
  motion.setState({ ...shownState, reducedMotion: true }, 0);
  const idle = { ...motion.step(16, 0) };
  motion.setPointer({
    pressed: true,
    pressX: 10,
    pressY: 5,
    pullX: 40,
    pullY: 10,
  });
  for (let t = 0; t < 600; t += 16) {
    if (t % 32 === 0) motion.setLevels(new Array(16).fill(0.8), t);
    const f = motion.step(16, t);
    expect(f.trace[0]).toBe(0);
    expect(f.trace[64]).toBe(0);
    expect(f.phase).toBe(idle.phase);
    expect(f.motion).toBe(0);
    expect(f.dropR).toBe(0);
    expect(f.lean).toBe(0);
    expect(f.press).toBe(0);
  }
  expect(height(motion.current)).toBeGreaterThan(0.25);
  expect(motion.current.radiance).toBeGreaterThan(0.3);
  const pause = motion.step(200, 800);
  expect(height(pause)).toBe(0);
  expect(pause.energy).toBe(0);
  expect(pause.amp).toBe(idle.amp);
  motion.setState({ ...shownState, reducedMotion: true, working: true }, 810);
  const work = motion.step(16, 826);
  expect(work.think).toBe(1);
  expect(height(work)).toBeGreaterThan(0.1);
  expect(work.radiance).toBeGreaterThan(idle.radiance);
});

test("the tug resists harder the further it goes and never passes 12 pt", () => {
  expect(rubberBand(0)).toBe(0);
  let previous = 0;
  let previousGain = Infinity;
  for (let r = 4; r <= 400; r += 4) {
    const travel = rubberBand(r);
    expect(travel).toBeGreaterThan(previous);
    expect(travel).toBeLessThan(12);
    expect(travel - previous).toBeLessThanOrEqual(previousGain);
    previousGain = travel - previous;
    previous = travel;
  }
});

// How far the drop reaches past the blob's rim, in points (negative: inside).
const protrusion = (shape: OrbShape, f: OrbFrame) => {
  const { halfWidth, halfHeight } = ORB_SHAPES[shape];
  const x = f.dropX * halfHeight;
  const y = f.dropY * halfHeight;
  const r = f.dropR * halfHeight;
  const n = Math.hypot(x, y) || 1;
  const tipX = x + (x / n) * r;
  const tipY = y + (y / n) * r;
  return shapeDistance(tipX, tipY, halfWidth, halfHeight);
};

for (const shape of ["capsule", "circle"] as const) {
  test(`a ${shape} tug draws a drop out toward the pointer, then melts it back without popping out the far side`, () => {
    const motion = new OrbMotion();
    motion.setShape(shape);
    motion.setState(shownState, 0);
    const held = { pressed: true, pressX: 4, pressY: 2, pullX: 0, pullY: 0 };
    motion.setPointer(held);
    let t = 0;
    for (; t < 400; t += 16) {
      // Holding without pulling shows nothing.
      expect(motion.step(16, t).dropR).toBe(0);
    }
    motion.setPointer({ ...held, pullX: 300, pullY: 0 });
    let furthest = -Infinity;
    for (; t < 1400; t += 16) {
      furthest = Math.max(furthest, protrusion(shape, motion.step(16, t)));
    }
    const pulled = motion.current;
    // Out the right-hand rim, level with the grab, by a clear few points.
    expect(pulled.dropX).toBeGreaterThan(0);
    expect(
      Math.abs(pulled.dropY * ORB_SHAPES[shape].halfHeight - 2),
    ).toBeLessThan(1e-6);
    expect(protrusion(shape, pulled)).toBeGreaterThan(6);
    // The tug plus the body's lean behind it.
    expect(furthest).toBeLessThanOrEqual(12 * 1.25);

    motion.setPointer({ ...held, pressed: false, pullX: 0, pullY: 0 });
    for (; t < 3000; t += 16) {
      const f = motion.step(16, t);
      // Never flips to the opposite side on the return swing.
      if (f.dropR > 0) expect(f.dropX).toBeGreaterThan(0);
    }
    expect(protrusion(shape, motion.current)).toBeLessThan(0);
    expect(motion.current.dropR).toBe(0);
    expect(motion.current.press).toBeLessThan(0.01);
  });
}

test("the first hair of a tug leaves the outline as it was", () => {
  const motion = new OrbMotion();
  motion.setState(shownState, 0);
  motion.setPointer({
    pressed: true,
    pressX: 0,
    pressY: 0,
    pullX: 0.02,
    pullY: 0,
  });
  let t = 0;
  for (; t < 400; t += 16) motion.step(16, t);
  // The drop sits on the rim with no neck yet, so it adds nothing.
  expect(protrusion("capsule", motion.current)).toBeLessThan(0.05);
  expect(motion.current.dropNeck).toBeLessThan(1e-3);
});

test("a press far outside the blob still tugs from inside it", () => {
  const motion = new OrbMotion();
  motion.setState(shownState, 0);
  motion.setPointer({
    pressed: true,
    pressX: 200,
    pressY: 0,
    pullX: 0,
    pullY: 60,
  });
  let t = 0;
  for (; t < 600; t += 16) motion.step(16, t);
  const f = motion.current;
  // The drop leaves the top rim, not a point out in the slack.
  expect(f.dropX * 24).toBeLessThanOrEqual(40);
  expect(f.dropY).toBeGreaterThan(0);
  expect(protrusion("capsule", f)).toBeGreaterThan(0);
});

test("the body leans after the drop and settles like a bubble on release", () => {
  const motion = new OrbMotion();
  motion.setState(shownState, 0);
  const held = { pressed: true, pressX: 0, pressY: 0, pullX: 0, pullY: 0 };
  motion.setPointer(held);
  motion.setPointer({ ...held, pullX: 0, pullY: 300 });
  let t = 0;
  for (; t < 1000; t += 16) motion.step(16, t);
  const peak = motion.current.lean;
  // Up the pull, by a few points: a quarter of the tug at most.
  expect(motion.current.tugY).toBeCloseTo(1, 6);
  expect(peak * 24).toBeGreaterThan(2);
  expect(peak * 24).toBeLessThanOrEqual(12 * 0.25 + 1e-6);

  motion.setPointer({ ...held, pressed: false });
  let swing = 0;
  for (; t < 2450; t += 16) swing = Math.min(swing, motion.step(16, t).lean);
  // One soft swing past rest, then still.
  expect(swing).toBeLessThan(0);
  expect(-swing).toBeLessThan(0.3 * peak);
  for (; t < 3000; t += 16) motion.step(16, t);
  expect(Math.abs(motion.current.lean)).toBeLessThan(0.002);
});

test("Prism responds on the first frame and separates syllables within 140 ms", () => {
  const motion = new OrbMotion();
  motion.setSpeakingMode("prism", 0);
  motion.setState(shownState, 0);
  const idle = height(motion.step(16, 0));
  const loud = Array(16).fill(0.75);
  motion.setLevels(loud, 16);
  const onset = height(motion.step(16, 16));
  for (let t = 32; t <= 320; t += 16) {
    motion.setLevels(loud, t);
    motion.step(16, t);
  }
  const peak = height(motion.current) - idle;
  expect(peak).toBeGreaterThan(0.35);
  expect(onset - idle).toBeGreaterThan(0.75 * peak);

  motion.setLevels(Array(16).fill(0), 336);
  for (let t = 336; t <= 464; t += 16) motion.step(16, t);
  expect(height(motion.current) - idle).toBeLessThan(0.1 * peak);
});

test("reduced motion tracks frequency shifts and rests on the first silent packet", () => {
  const motion = new OrbMotion();
  motion.setSpeakingMode("prism", 0);
  motion.setState({ ...shownState, reducedMotion: true }, 0);
  const idle = { ...motion.step(16, 0) };
  motion.setLevels(Array(16).fill(0).fill(1, 0, 4), 16);
  const bass = motion.step(16, 16).trace.slice();
  motion.setLevels(Array(16).fill(0).fill(1, 12), 32);
  const treble = motion.step(16, 32).trace.slice();
  expect(Math.abs(bass[14])).toBeGreaterThan(Math.abs(treble[14]));
  expect(Math.abs(treble[54])).toBeGreaterThan(Math.abs(bass[54]));
  motion.setLevels(Array(16).fill(0), 48);
  const rest = motion.step(16, 48);
  expect(height(rest)).toBe(0);
  expect(rest.radiance).toBe(idle.radiance);
});

test("a change in low harmonics travels across Prism even at constant loudness", () => {
  const motion = new OrbMotion();
  motion.setSpeakingMode("prism", 0);
  motion.setState(shownState, 0);
  const low = Array(16).fill(0).fill(0.95, 0, 2);
  const upper = Array(16).fill(0).fill(0.95, 2, 4);
  const positions = new Set<number>();
  for (let t = 0; t < 1520; t += 8) {
    motion.setLevels(t < 1120 ? low : upper, t);
    const f = motion.step(8, t);
    if (t === 1112)
      expect(Math.max(...f.fold.map(Math.abs))).toBeLessThan(0.001);
    if (t < 1120) continue;
    const trough = Math.min(...f.fold);
    if (trough < -0.025)
      positions.add(Math.floor((f.fold.indexOf(trough) * 3) / 65));
  }
  expect([...positions]).toEqual([2, 1, 0]);
});

test("Prism releases if meter packets stop and clears its contour between sessions", () => {
  const motion = new OrbMotion();
  motion.setSpeakingMode("prism", 0);
  motion.setState(shownState, 0);
  motion.setLevels(Array(16).fill(1), 0);
  let peak = 0;
  for (let t = 0; t <= 208; t += 16)
    peak = Math.max(peak, height(motion.step(16, t)));
  expect(peak).toBeGreaterThan(0.4);
  expect(height(motion.current)).toBeLessThan(0.1 * peak);
  motion.setState({ ...shownState, visible: false }, 210);
  motion.setState(shownState, 220);
  expect(motion.step(16, 236).fold.every((y) => y === 0)).toBe(true);
});

test("Prism breathes in pauses only, with a static Reduce Motion alternative", () => {
  const motion = new OrbMotion();
  motion.setSpeakingMode("prism", 0);
  motion.setState(shownState, 0);
  for (let t = 0; t <= 1200; t += 16) motion.step(16, t);
  const idle = motion.current;
  expect(idle.idleBreath).toBeGreaterThan(0.9);
  expect(idle.idleDrift).toBeGreaterThan(0.5);
  expect(height(idle)).toBe(0);
  motion.setLevels(Array(16).fill(0.75), 1216);
  const voice = motion.step(16, 1216);
  expect(Math.abs(voice.idleBreath) + Math.abs(voice.idleDrift)).toBe(0);
  expect(height(voice)).toBeGreaterThan(0.27);
  motion.clearLevels();
  for (let t = 1232; t <= 3600; t += 16) motion.step(16, t);
  expect(motion.current.idleBreath).toBeLessThan(-0.9);
  motion.setState({ ...shownState, reducedMotion: true }, 3600);
  for (const t of [3616, 4800, 6000]) {
    const still = motion.step(16, t);
    expect(Math.abs(still.idleBreath) + Math.abs(still.idleDrift)).toBe(0);
  }
});
