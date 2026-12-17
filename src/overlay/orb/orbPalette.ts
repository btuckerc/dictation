// Light colours for the orb, as OKLCH stops the shader turns into linear RGB
// (it applies the arming/thinking chroma and the thinking hue drift itself).
export type OrbColorMode = "rainbow" | "accent";

interface Stop {
  L: number;
  C: number;
  h: number;
}

export interface OrbPalette {
  /** Ribbon strands: 4 × (L, C, hue°). */
  strands: Float32Array;
}

const stop = (L: number, C: number, h: number): Stop => ({ L, C, h });

// An uninterrupted sweep from aqua through periwinkle to orchid.
const RAINBOW_STRANDS = [
  stop(0.8, 0.15, 190),
  stop(0.66, 0.2, 279),
  stop(0.73, 0.16, 243),
  stop(0.72, 0.19, 316),
];
// White and grey accents: moonstone, a white light with a cold dispersion
// rather than a flat grey slab.
const PEARL_STRANDS = [
  stop(0.97, 0.012, 250),
  stop(0.86, 0.04, 240),
  stop(0.72, 0.05, 265),
  stop(0.58, 0.035, 285),
];
const NEUTRAL_CHROMA = 0.04;

const clamp = (x: number, lo: number, hi: number) =>
  Math.max(lo, Math.min(hi, x));

const srgbToLinear = (c: number) =>
  c <= 0.04045 ? c / 12.92 : Math.pow((c + 0.055) / 1.055, 2.4);

function hexToOklch(hex: string): Stop | null {
  const match = /^#?([0-9a-f]{6})$/i.exec(hex.trim());
  if (!match) return null;
  const n = parseInt(match[1], 16);
  const r = srgbToLinear(((n >> 16) & 255) / 255);
  const g = srgbToLinear(((n >> 8) & 255) / 255);
  const b = srgbToLinear((n & 255) / 255);
  const l = Math.cbrt(0.4122214708 * r + 0.5363325363 * g + 0.0514459929 * b);
  const m = Math.cbrt(0.2119034982 * r + 0.6806995451 * g + 0.1073969566 * b);
  const s = Math.cbrt(0.0883024619 * r + 0.2817188376 * g + 0.6299787005 * b);
  const L = 0.2104542553 * l + 0.793617785 * m - 0.0040720468 * s;
  const A = 1.9779984951 * l - 2.428592205 * m + 0.4505937099 * s;
  const B = 0.0259040371 * l + 0.7827717662 * m - 0.808675766 * s;
  const h = (Math.atan2(B, A) * 180) / Math.PI;
  return { L, C: Math.hypot(A, B), h: h < 0 ? h + 360 : h };
}

function inGamut({ L, C, h }: Stop): boolean {
  const a = C * Math.cos((h * Math.PI) / 180);
  const b = C * Math.sin((h * Math.PI) / 180);
  const l = (L + 0.3963377774 * a + 0.2158037573 * b) ** 3;
  const m = (L - 0.1055613458 * a - 0.0638541728 * b) ** 3;
  const s = (L - 0.0894841775 * a - 1.291485548 * b) ** 3;
  const rgb = [
    4.0767416621 * l - 3.3077115913 * m + 0.2309699292 * s,
    -1.2684380046 * l + 2.6097574011 * m - 0.3413193965 * s,
    -0.0041960863 * l - 0.7034186147 * m + 1.707614701 * s,
  ];
  return rgb.every((c) => c >= -0.001 && c <= 1.001);
}

// Pull chroma in until the colour is displayable; stops brighter than white
// are the bloom of the core and are left alone.
function gamutFit(s: Stop): Stop {
  if (s.L >= 1) return s;
  const fitted = { ...s };
  for (let i = 0; i < 12 && !inGamut(fitted); i++) fitted.C *= 0.88;
  return fitted;
}

function accentStops(hex: string): Stop[] {
  const base = hexToOklch(hex);
  if (!base || base.C < NEUTRAL_CHROMA) {
    return PEARL_STRANDS;
  }
  const h0 = base.h;
  const C = clamp(base.C * 1.15, 0.12, 0.24); // never flat, never neon
  // Yellows turn olive when darkened, so their shadow side leans amber.
  const yellow = h0 > 60 && h0 < 140;
  const dark = yellow ? -34 : 30;
  const lite = yellow ? -14 : -12;
  const strands = [
    stop(0.88, C * 0.7, h0 + lite),
    stop(0.74, C, h0 - 2),
    stop(0.64, C, h0 + dark * 0.5),
    stop(0.56, C * 0.85, h0 + dark),
  ];
  if (yellow) for (const s of strands) s.L = Math.max(s.L, 0.66);
  return strands;
}

export function orbPalette(mode: OrbColorMode, accent: string): OrbPalette {
  const stops = mode === "accent" ? accentStops(accent) : RAINBOW_STRANDS;
  return {
    strands: new Float32Array(
      stops.map(gamutFit).flatMap(({ L, C, h }) => [L, C, h]),
    ),
  };
}
