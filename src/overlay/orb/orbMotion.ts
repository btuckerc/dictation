// Drive the interior light from microphone levels and the outer shape from touch.
export const ORB_BANDS = 16;

export interface OrbStateInput {
  visible: boolean;
  ready: boolean;
  working: boolean;
  processing: boolean;
  reducedMotion: boolean;
}

export interface OrbFrame {
  presence: number;
  ready: number;
  think: number;
  energy: number;
  low: number;
  mid: number;
  high: number;
  phase: number;
  amp: number;
  hue: number;
  mouthMix: number;
  motion: number;
  radiance: number;
  /** Slow expansion and colour drift, confined to listening pauses. */
  idleBreath: number;
  idleDrift: number;
  press: number;
  /** Tugged drop: centre and radius in blob half-height units, y up; the
   * radius is 0 at rest. */
  dropX: number;
  dropY: number;
  dropR: number;
  /** Softness of the neck joining the drop to the blob, half-height units. */
  dropNeck: number;
  /** How far the drop is drawn out along the pull, 0 = round. */
  dropStretch: number;
  /** Pull direction (unit) and how far the body leans along it, half-height
   * units; negative for the brief swing past rest after a release. */
  tugX: number;
  tugY: number;
  lean: number;
  /** Half-width and displacement of the light in half-height units. */
  trace: Float32Array;
  fold: Float32Array;
}

export type OrbSpeechMode = "ribbon" | "prism";

export const LEVEL_TIMEOUT_MS = 160;
const TAU = Math.PI * 2;
const APPEAR_MS = 190;
const LEAVE_MS = 160;
const ONSET_RISE = 0.12;
const ONSET_REFRACTORY_MS = 120;
const MODE_BLEND_MS = 220;

const follow = (
  value: number,
  target: number,
  dt: number,
  attackMs: number,
  releaseMs: number,
) => {
  const tau = (target > value ? attackMs : releaseMs) / 1000;
  return value + (target - value) * (1 - Math.exp(-dt / tau));
};

const unit = (x: number) => Math.max(0, Math.min(1, x));

export function mouthDrive(e: number, low: number, mid: number, high: number) {
  return unit((0.55 * e + 0.15 * low + 0.23 * mid + 0.07 * high - 0.05) / 0.95);
}

export function mouthOnset(
  fast: number,
  slow: number,
  armed: boolean,
  sinceMs: number,
) {
  const excess = fast - slow - (0.055 + 0.045 * slow);
  if (!armed || sinceMs < 120 || fast < 0.1 || excess < 0) return 0;
  return unit(0.35 + excess / 0.35);
}

export function mouthRearmed(fast: number, slow: number) {
  return fast - slow < 0.018 + 0.02 * slow;
}

// Exact solution of an under-damped unit-mass spring. The selected damping
// ratios stay below one, so this remains finite and preserves release velocity.
class Spring {
  x = 0;
  v = 0;
  private readonly k: number;
  private readonly half: number;
  private readonly omega: number;

  constructor(k: number, damping: number) {
    this.k = k;
    this.half = damping / 2;
    this.omega = Math.sqrt(k - this.half * this.half);
  }

  snap(x = 0) {
    this.x = x;
    this.v = 0;
  }

  step(target: number, dt: number) {
    const y = this.x - target;
    const c = Math.cos(this.omega * dt);
    const s = Math.sin(this.omega * dt) / this.omega;
    const decay = Math.exp(-this.half * dt);
    const v = this.v;
    this.x = target + decay * (y * c + (v + this.half * y) * s);
    this.v = decay * (v * c - (this.half * v + this.k * y) * s);
  }
}

// The current level opens both folds immediately. Their contours follow
// changes in the last 256 ms of sound, independent of absolute pitch.
class PrismMotion {
  private target = 0;
  private voice = 0;
  private tone = 0;
  private mean = 0;
  private change = 0;
  private quiet = 0;
  private history: { at: number; value: number }[] = [];

  clear() {
    this.target = this.tone = 0;
  }

  reset() {
    this.clear();
    this.voice = this.mean = this.change = this.quiet = 0;
    this.history.length = 0;
  }

  sample(rms: number, low: number, balance: number, drive: number) {
    this.target = drive;
    this.tone = 0.65 * rms + 0.35 * low + 0.22 * balance;
  }

  step(dt: number, now: number, input: OrbStateInput, f: OrbFrame) {
    const still = input.reducedMotion;
    this.voice = still
      ? this.target
      : follow(this.voice, this.target, dt, 9, 54);
    const v = this.voice;
    this.quiet = this.target ? 0 : this.quiet + dt;
    const h = this.history;
    if (still || this.quiet > 0.18) {
      h.length = 0;
      this.mean = this.change = 0;
    } else {
      this.mean = follow(this.mean, this.tone, dt, 96, 96);
      this.change = follow(
        this.change,
        Math.tanh((this.tone - this.mean) / 0.16),
        dt,
        32,
        32,
      );
      while (h.length && h[0].at < now - 340) h.shift();
      if (h.length || this.target) h.push({ at: now, value: this.change });
    }
    f.radiance = (input.ready ? 0.22 : 0.08) + 0.73 * v;
    f.radiance += (0.55 - f.radiance) * f.think;
    // Keep the ambient clock independent of voice speed. Let even a quiet
    // syllable take over without waiting for the current breath to finish.
    const idle = still
      ? 0
      : f.ready * (1 - f.think) * (1 - unit(v / 0.28)) ** 2;
    f.idleBreath = idle * Math.sin((TAU * now) / 4800);
    f.idleDrift = idle * Math.sin((TAU * now) / 7100);
    const pulse = still ? 0 : Math.sin(f.phase);
    for (let i = 0; i < 65; i++) {
      const x = i / 32 - 1;
      // Round off the shoulders before fading the tips into black.
      const taper = Math.sqrt((1 - x * x) * (1 - 0.55 * x * x));
      const at = now - (64 - i) * 4;
      // Smooth only the contour. A compact kernel keeps frame cost bounded.
      let sum = 0,
        weight = 0;
      for (const point of h) {
        const d = (point.at - at) / 76;
        if (Math.abs(d) >= 1) continue;
        const w = (1 - d * d) ** 3;
        weight += w;
        sum += point.value * w;
      }
      const z = sum / Math.max(1, weight);
      const tilt = still ? x * (f.high - f.low) : 0;
      const width = v * (0.48 + 0.19 * tilt);
      f.trace[i] = taper * (width + (0.21 + 0.04 * pulse - width) * f.think);
      f.fold[i] =
        taper * (0.42 * v * z * (1 - f.think) + 0.12 * pulse * x * f.think);
    }
  }
}

export interface OrbPointerInput {
  pressed: boolean;
  /** Where the drop was grabbed, points from the blob centre, y up. */
  pressX: number;
  pressY: number;
  /** Pointer travel since the press, points, y up (0 when released). */
  pullX: number;
  pullY: number;
}

export type OrbShape = "capsule" | "circle";

/** Blob half extents in points. Apple's standalone control is a capsule. */
export const ORB_SHAPES: Record<
  OrbShape,
  { halfWidth: number; halfHeight: number }
> = {
  capsule: { halfWidth: 40, halfHeight: 24 },
  circle: { halfWidth: 28, halfHeight: 28 },
};

/** Signed distance to a horizontal capsule (a circle when square), points. */
export function shapeDistance(
  x: number,
  y: number,
  halfWidth: number,
  halfHeight: number,
) {
  const run = Math.max(0, Math.abs(x) - (halfWidth - halfHeight));
  return Math.hypot(run, y) - halfHeight;
}

// A tug draws a small drop out of the rim toward the pointer: it grows from
// just inside the edge, stays joined by a neck, draws the body after it, and
// melts back on release.
// With the lean and the teardrop the tip stays within about 18 pt of the rim,
// inside the 24 pt of window slack.
const TUG_LIMIT_PT = 12;
const RUBBER_BAND = 0.55;
// Drop radius and the width of the neck joining it to the blob, per blob
// half-height. The drop rests just inside the rim; the neck grows over the
// first NECK_GROW_PT of a tug, so a resting drop adds nothing to the outline.
const DROP_RADIUS = 0.42;
const DROP_NECK = 0.35;
const NECK_GROW_PT = 6;
// The drop thins and draws out into a teardrop along the pull, like water
// keeping its volume.
const DROP_THIN = 0.2;
const DROP_STRETCH = 0.35;
// The whole body leans after the drop: the pulled side swells out by up to a
// quarter of the tug and narrows, the far side stays put. On release it
// settles like a bubble, one soft swing past rest and back.
const LEAN_GAIN = 0.25;
const LEAN_HOLD_OMEGA = TAU / 0.2;
const LEAN_BACK_OMEGA = TAU / 0.34;
const LEAN_BACK_DAMPING = 0.42;
const HOLD_OMEGA = TAU / 0.12;
const BACK_OMEGA = TAU / 0.22;
const PRESS_OMEGA = TAU / 0.16;

/** Bounded tug travel with increasing resistance, in points. */
export function rubberBand(r: number) {
  if (r <= 0) return 0;
  return TUG_LIMIT_PT * (1 - 1 / (1 + (RUBBER_BAND * r) / TUG_LIMIT_PT));
}

class DropTug {
  private pointer: OrbPointerInput = {
    pressed: false,
    pressX: 0,
    pressY: 0,
    pullX: 0,
    pullY: 0,
  };
  private readonly press = new Spring(
    PRESS_OMEGA * PRESS_OMEGA,
    2 * 0.95 * PRESS_OMEGA,
  );
  private readonly holdX = new Spring(
    HOLD_OMEGA * HOLD_OMEGA,
    2 * 0.95 * HOLD_OMEGA,
  );
  private readonly holdY = new Spring(
    HOLD_OMEGA * HOLD_OMEGA,
    2 * 0.95 * HOLD_OMEGA,
  );
  private readonly backX = new Spring(
    BACK_OMEGA * BACK_OMEGA,
    2 * 0.95 * BACK_OMEGA,
  );
  private readonly backY = new Spring(
    BACK_OMEGA * BACK_OMEGA,
    2 * 0.95 * BACK_OMEGA,
  );
  private readonly leanHold = new Spring(
    LEAN_HOLD_OMEGA * LEAN_HOLD_OMEGA,
    2 * 0.85 * LEAN_HOLD_OMEGA,
  );
  private readonly leanBack = new Spring(
    LEAN_BACK_OMEGA * LEAN_BACK_OMEGA,
    2 * LEAN_BACK_DAMPING * LEAN_BACK_OMEGA,
  );
  private lean = 0;
  private leanV = 0;
  private halfWidth = ORB_SHAPES.capsule.halfWidth;
  private halfHeight = ORB_SHAPES.capsule.halfHeight;
  private grabX = 0;
  private grabY = 0;
  private x = 0;
  private y = 0;
  private vx = 0;
  private vy = 0;
  private dirX = 1;
  private dirY = 0;

  setShape(shape: OrbShape) {
    this.halfWidth = ORB_SHAPES[shape].halfWidth;
    this.halfHeight = ORB_SHAPES[shape].halfHeight;
    this.grabX = this.grabY = 0;
  }

  set(next: OrbPointerInput) {
    const wasPressed = this.pointer.pressed;
    this.pointer = next;
    if (next.pressed && !wasPressed) {
      // A press in the slack still tugs from inside the drop.
      const inside = this.halfHeight * 0.85;
      const d = shapeDistance(
        next.pressX,
        next.pressY,
        this.halfWidth,
        this.halfHeight,
      );
      const k = Math.max(1, (d + this.halfHeight) / inside);
      this.grabX = next.pressX / k;
      this.grabY = next.pressY / k;
    }
  }

  /** Where a ray from the grab point along (dx, dy) leaves the blob. */
  private rim(dx: number, dy: number) {
    let lo = 0;
    let hi = 2 * (this.halfWidth + this.halfHeight);
    for (let i = 0; i < 24; i++) {
      const mid = (lo + hi) / 2;
      const d = shapeDistance(
        this.grabX + dx * mid,
        this.grabY + dy * mid,
        this.halfWidth,
        this.halfHeight,
      );
      if (d < 0) lo = mid;
      else hi = mid;
    }
    return lo;
  }

  step(dt: number, input: OrbStateInput, f: OrbFrame) {
    const p = this.pointer;
    if (input.reducedMotion) {
      this.press.snap();
      this.x = this.y = this.vx = this.vy = 0;
      this.lean = this.leanV = 0;
    } else {
      const r = p.pressed ? Math.hypot(p.pullX, p.pullY) : 0;
      const gain = r > 0 ? rubberBand(r) / r : 0;
      const tx = p.pressed ? p.pullX * gain : 0;
      const ty = p.pressed ? p.pullY * gain : 0;
      const sx = p.pressed ? this.holdX : this.backX;
      const sy = p.pressed ? this.holdY : this.backY;
      sx.x = this.x;
      sx.v = this.vx;
      sx.step(tx, dt);
      sy.x = this.y;
      sy.v = this.vy;
      sy.step(ty, dt);
      this.x = sx.x;
      this.vx = sx.v;
      this.y = sy.x;
      this.vy = sy.v;
      // The drop only ever melts back into the rim; it never pops out of the
      // opposite side on a spring's last swing.
      if (!p.pressed && this.x * this.dirX + this.y * this.dirY < 0)
        this.x = this.y = this.vx = this.vy = 0;
      this.press.step(p.pressed ? 1 : 0, dt);
      const lean = p.pressed ? this.leanHold : this.leanBack;
      lean.x = this.lean;
      lean.v = this.leanV;
      lean.step(p.pressed ? LEAN_GAIN * Math.hypot(this.x, this.y) : 0, dt);
      this.lean = lean.x;
      this.leanV = lean.v;
    }
    f.press = unit(this.press.x);
    const travel = Math.hypot(this.x, this.y);
    const hh = this.halfHeight;
    if (p.pressed && travel >= 1e-3) {
      this.dirX = this.x / travel;
      this.dirY = this.y / travel;
    }
    f.tugX = this.dirX;
    f.tugY = this.dirY;
    f.lean = this.lean / hh;
    f.dropStretch = (DROP_STRETCH * travel) / TUG_LIMIT_PT;
    if (travel < 1e-3) {
      f.dropX = f.dropY = f.dropR = f.dropNeck = 0;
      return;
    }
    const radius = DROP_RADIUS * hh * (1 - (DROP_THIN * travel) / TUG_LIMIT_PT);
    // Until its neck has formed the drop hides below the rim, so the first
    // and last points of a tug never show a hard crease.
    let grow = unit(travel / NECK_GROW_PT);
    grow = grow * grow * (3 - 2 * grow);
    // The rim has leaned out ahead of the drop; start from where it now is.
    const reach =
      this.rim(this.dirX, this.dirY) +
      Math.max(0, this.lean) -
      radius * (1 + 0.5 * (1 - grow));
    f.dropX = (this.grabX + this.dirX * (reach + travel)) / hh;
    f.dropY = (this.grabY + this.dirY * (reach + travel)) / hh;
    f.dropR = radius / hh;
    f.dropNeck = DROP_NECK * grow;
  }
}

const cubicBezier = (x1: number, y1: number, x2: number, y2: number) => {
  const bx = (t: number) =>
    3 * (1 - t) * (1 - t) * t * x1 + 3 * (1 - t) * t * t * x2 + t * t * t;
  const by = (t: number) =>
    3 * (1 - t) * (1 - t) * t * y1 + 3 * (1 - t) * t * t * y2 + t * t * t;
  return (x: number) => {
    if (x <= 0) return 0;
    if (x >= 1) return 1;
    let lo = 0;
    let hi = 1;
    for (let i = 0; i < 24; i++) {
      const mid = (lo + hi) / 2;
      if (bx(mid) < x) lo = mid;
      else hi = mid;
    }
    return by((lo + hi) / 2);
  };
};
const easeOut = cubicBezier(0, 0, 0.58, 1);
const easeIn = cubicBezier(0.42, 0, 1, 1);

export class OrbMotion {
  private input: OrbStateInput = {
    visible: false,
    ready: false,
    working: false,
    processing: false,
    reducedMotion: false,
  };
  private levelTargets = { energy: 0, low: 0, mid: 0, high: 0 };
  private voice = 0;
  private fastEnergy = 0;
  private sampleAt = -Infinity;
  private lastOnset = -Infinity;
  private presenceFrom = 0;
  private presenceTo = 0;
  private presenceStart = 0;
  private presenceMs = APPEAR_MS;
  private readyBloom = 0;
  private clock = 0;
  private readonly prism = new PrismMotion();
  private readonly touch = new DropTug();
  private mouthFrom = 0;
  private mouthTo = 0;
  private mouthStart = 0;
  private frame: OrbFrame = {
    presence: 0,
    ready: 0,
    think: 0,
    energy: 0,
    low: 0,
    mid: 0,
    high: 0,
    phase: 0,
    amp: 0,
    hue: 0,
    mouthMix: 0,
    motion: 1,
    radiance: 0.18,
    idleBreath: 0,
    idleDrift: 0,
    press: 0,
    dropX: 0,
    dropY: 0,
    dropR: 0,
    dropNeck: 0,
    dropStretch: 0,
    tugX: 1,
    tugY: 0,
    lean: 0,
    trace: new Float32Array(65),
    fold: new Float32Array(65),
  };

  get current(): OrbFrame {
    return this.frame;
  }

  get gone(): boolean {
    return !this.input.visible && this.frame.presence <= 0.001;
  }

  setSpeakingMode(mode: OrbSpeechMode, now: number) {
    const target = mode === "prism" ? 1 : 0;
    if (target === this.mouthTo) return;
    this.mouthFrom = this.frame.mouthMix;
    this.mouthTo = target;
    this.mouthStart = now;
    if (this.gone || this.input.reducedMotion) {
      this.mouthFrom = target;
      this.frame.mouthMix = target;
    }
  }

  setPointer(pointer: OrbPointerInput) {
    this.touch.set(pointer);
  }

  setShape(shape: OrbShape) {
    this.touch.setShape(shape);
  }

  setState(next: OrbStateInput, now: number) {
    const prev = this.input;
    this.input = next;
    if (next.visible !== prev.visible) {
      if (next.visible) this.prism.reset();
      this.presenceFrom = this.frame.presence;
      this.presenceTo = next.visible ? 1 : 0;
      this.presenceStart = now;
      this.presenceMs = next.visible ? APPEAR_MS : LEAVE_MS;
      if (next.visible) {
        const f = this.frame;
        f.ready = 0;
        f.think = next.working ? 1 : 0;
        f.energy = 0;
        f.low = 0;
        f.mid = 0;
        f.high = 0;
        f.hue = 0;
        this.voice = 0;
        this.fastEnergy = 0;
        this.readyBloom = 0;
      }
    }
    if (next.ready && !prev.ready && next.visible) this.readyBloom = 1;
    if (!next.ready || next.working || !next.visible) this.clearLevels();
  }

  clearLevels() {
    this.sampleAt = -Infinity;
    this.levelTargets.energy = 0;
    this.levelTargets.low = 0;
    this.levelTargets.mid = 0;
    this.levelTargets.high = 0;
    this.prism.clear();
  }

  setLevels(bands: ArrayLike<number>, now: number) {
    let peak = 0;
    let power = 0;
    let low = 0,
      balance = 0;
    let mid = 0;
    let high = 0;
    for (let i = 0; i < ORB_BANDS; i++) {
      const value = Math.max(0, Math.min(1, Number(bands[i]) || 0));
      peak = Math.max(peak, value);
      power += value * value;
      if (i < 4) {
        low += value;
        balance += i < 2 ? value : -value;
      } else if (i < 10) mid += value;
      else high += value;
    }
    const rms = Math.sqrt(power / ORB_BANDS);
    const energy = Math.min(1, 0.5 * peak + 0.5 * rms);
    this.sampleAt = now;
    this.levelTargets.energy = energy;
    this.levelTargets.low = low / 4;
    this.levelTargets.mid = mid / 6;
    this.levelTargets.high = high / 6;
    if (this.input.visible && this.input.ready && !this.input.working)
      this.prism.sample(
        rms,
        low / 4,
        balance / 2,
        mouthDrive(
          energy,
          this.levelTargets.low,
          this.levelTargets.mid,
          this.levelTargets.high,
        ),
      );
    if (
      energy - this.fastEnergy > ONSET_RISE &&
      now - this.lastOnset > ONSET_REFRACTORY_MS &&
      !this.input.reducedMotion
    ) {
      this.lastOnset = now;
      this.readyBloom = Math.min(1, this.readyBloom + 0.6 * energy);
    }
    this.fastEnergy = energy;
  }

  step(dtMs: number, now: number): OrbFrame {
    const dt = Math.max(0.001, Math.min(0.064, dtMs / 1000));
    const f = this.frame;
    const input = this.input;
    const still = input.reducedMotion;
    this.clock += dt;

    if (still) f.presence = this.presenceTo;
    else {
      const progress = (now - this.presenceStart) / this.presenceMs;
      const eased = this.presenceTo > this.presenceFrom ? easeOut : easeIn;
      f.presence =
        this.presenceFrom +
        (this.presenceTo - this.presenceFrom) * eased(progress);
    }

    const fresh = now - this.sampleAt <= LEVEL_TIMEOUT_MS;
    if (!fresh && this.sampleAt !== -Infinity) this.clearLevels();
    const t = this.levelTargets;
    f.energy = still ? t.energy : follow(f.energy, t.energy, dt, 10, 62);
    f.low = still ? t.low : follow(f.low, t.low, dt, 10, 62);
    f.mid = still ? t.mid : follow(f.mid, t.mid, dt, 10, 62);
    f.high = still ? t.high : follow(f.high, t.high, dt, 10, 62);
    this.voice = still ? t.energy : follow(this.voice, t.energy, dt, 9, 56);
    f.ready = still
      ? Number(input.ready)
      : follow(f.ready, Number(input.ready), dt, 30, 90);
    f.think = still
      ? Number(input.working)
      : follow(f.think, Number(input.working), dt, 130, 160);

    this.readyBloom = Math.max(0, this.readyBloom - dt / 0.6);
    const wave = (period: number) =>
      still ? 0 : Math.sin((TAU * this.clock) / period);
    const armAmp = 0.05 + 0.012 * wave(11);
    const listenAmp =
      0.13 + 0.38 * this.voice + (still ? 0 : 0.04 * this.readyBloom);
    const thinkAmp = 0.32;
    const waiting = armAmp + (listenAmp - armAmp) * f.ready;
    f.amp = waiting + (thinkAmp - waiting) * f.think;
    const speed = still ? 0 : 1.1 + 3.6 * this.voice * f.ready + f.think * 3;
    f.phase = (f.phase + dt * speed) % (TAU * 1000);
    f.hue = still ? 0 : (f.hue + dt * f.think * 0.55) % TAU;

    const blend = unit((now - this.mouthStart) / MODE_BLEND_MS);
    f.mouthMix = still
      ? this.mouthTo
      : this.mouthFrom +
        (this.mouthTo - this.mouthFrom) * blend * blend * (3 - 2 * blend);
    f.motion = still ? 0 : 1;
    this.touch.step(dt, input, f);
    // Begin release after three missed meter packets, before the hard expiry.
    if (now - this.sampleAt > 72) this.prism.clear();
    this.prism.step(dt, now, input, f);
    return f;
  }
}
