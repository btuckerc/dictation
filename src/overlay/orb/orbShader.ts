// One analytic pass. The surface stays matte all the way to the edge.
// Only the light suspended inside it responds to the microphone.

export const ORB_VERTEX_SHADER = `#version 300 es
in vec2 aPosition;
void main() {
  gl_Position = vec4(aPosition, 0.0, 1.0);
}
`;

export const ORB_FRAGMENT_SHADER = `#version 300 es
precision highp float;

uniform vec2 uCenter;
uniform vec2 uHalf;
uniform float uPresence;
uniform float uReady;
uniform float uThink;
uniform float uEnergy;
uniform float uLow;
uniform float uMid;
uniform float uHigh;
uniform float uPhase;
uniform float uAmp;
uniform float uHue;
uniform vec3 uStrand[4];
uniform float uMouthMix;
uniform float uRadiance;
uniform vec2 uIdle;
uniform float uPress;
uniform vec4 uDrop;   // tugged drop: centre xy, radius, neck; half-height units
uniform vec4 uTug;    // pull direction xy, body lean (half-height), drop stretch
uniform float uTrace[65];
uniform float uFold[65];

out vec4 outColor;

const float RIBBON_Y = 0.04;

const float DROP_FLOOR = 0.6;
// The leaning side narrows as it swells, so the body keeps its volume.
const float LEAN_SQUEEZE = 0.9;

float gAspect;
float gChroma;
float gGain;
vec3 gCol[4];
vec3 oklabToLinear(vec3 lab) {
  float l_ = lab.x + 0.3963377774 * lab.y + 0.2158037573 * lab.z;
  float m_ = lab.x - 0.1055613458 * lab.y - 0.0638541728 * lab.z;
  float s_ = lab.x - 0.0894841773 * lab.y - 1.2914855480 * lab.z;
  return max(vec3(0.0), vec3(
     4.0767416621 * l_ * l_ * l_ - 3.3077115913 * m_ * m_ * m_ + 0.2309699292 * s_ * s_ * s_,
    -1.2684380046 * l_ * l_ * l_ + 2.6097574011 * m_ * m_ * m_ - 0.3413193965 * s_ * s_ * s_,
    -0.0041960863 * l_ * l_ * l_ - 0.7034186147 * m_ * m_ * m_ + 1.7076147010 * s_ * s_ * s_));
}
vec3 oklch(float L, float C, float hDeg) {
  float h = radians(hDeg) + uHue;
  return oklabToLinear(vec3(L, C * cos(h), C * sin(h)));
}
vec3 linearToSrgb(vec3 c) {
  c = clamp(c, 0.0, 1.0);
  return mix(12.92 * c, 1.055 * pow(c, vec3(1.0 / 2.4)) - 0.055, step(0.0031308, c));
}
// Normalised radius: 1 on the rim, 0 on the spine. A capsule is a straight
// run capped by half circles, so its ends are true semicircles; at aspect 1
// it is a circle. A tugged drop is smooth-unioned onto it in the same
// distance field, so it is the body's own rim drawn out, not a second ball
// with its own dome, lip and shadow.
float blobRadius(vec2 p) {
  vec2 dir = uTug.xy;
  vec2 dropP = p;
  // The body leans after the pull: its near side follows by uTug.z, the far
  // side stays put, and the leaning side narrows. Sampled backwards.
  float support = (gAspect - 1.0) * abs(dir.x) + 1.0;
  float along = dot(p, dir);
  float w = smoothstep(-support, support, along);
  vec2 across = p - dir * along;
  p = dir * (along - uTug.z * w * w) + across * (1.0 + LEAN_SQUEEZE * uTug.z * w);
  vec2 q = vec2(max(abs(p.x) - (gAspect - 1.0), 0.0), p.y);
  float s = length(q);
  if (uDrop.z <= 0.0) return s;
  // A teardrop, drawn out along the pull.
  vec2 fromDrop = dropP - uDrop.xy;
  float dropAlong = dot(fromDrop, dir);
  vec2 dropAcross = fromDrop - dir * dropAlong;
  float stretch = 1.0 + uTug.w * step(0.0, dropAlong);
  vec2 dropQ = dropAcross + dir * dropAlong / stretch;
  // Rounded at its centre (a hyperbola, same rim), so the drop's middle is a
  // smooth dome of the one surface, not a cone tip that catches a dark dot.
  float round2 = 0.25 * uDrop.z * uDrop.z;
  float r = sqrt(dot(dropQ, dropQ) + round2);
  // The neck is a smooth union of true distances, so it is equally soft on
  // the body and the drop side.
  float bodyD = s - 1.0;
  float dropD = r - sqrt(uDrop.z * uDrop.z + round2);
  float neck = max(uDrop.w, 1e-4);
  float h = clamp(0.5 + 0.5 * (dropD - bodyD) / neck, 0.0, 1.0);
  // Deep inside the body the drop is the same water: fade the union back to
  // the body there, so it never shows as a lens of its own.
  h = mix(h, 1.0, 1.0 - smoothstep(DROP_FLOOR, 0.97, s));
  float d = mix(dropD, bodyD, h) - neck * h * (1.0 - h);
  return 1.0 + d;
}

float bell(float u) {
  float x = u * 1.7;
  float k = 2.0 / (2.0 + x * x * x * x);
  return k * k;
}

// Ribbon mode remains the original soft, filled Siri-like wave. Prism mode
// uses the recent speech contour instead of travelling oscillators.
vec3 strand(vec2 q, float u, float taper, float amp, float k, float ph, float at, vec3 col, float soft) {
  float c = amp * bell(u - at) * sin(k * u + ph);
  float w = (0.02 + 0.05 * soft) * (0.35 + 0.65 * taper);
  float outside = max(0.0, abs(q.y - 0.5 * c) - 0.5 * abs(c));
  float fill = exp(-(outside * outside) / (w * w));
  float across = clamp(abs(q.y) / max(abs(c), w), 0.0, 1.0);
  float grad = mix(1.0, 0.08, sqrt(across));
  float halo = exp(-(outside * outside) / (36.0 * w * w)) * 0.08 / (1.0 + soft);
  return col * (fill * grad + halo) * taper;
}
vec3 waveRibbon(vec2 q, float soft) {
  q.y -= RIBBON_Y;
  float u = q.x / (gAspect * 0.9);
  float taper = max(0.0, 1.0 - u * u);
  float a = uAmp;
  float drift = 0.12 * uPhase;
  vec3 light = strand(q, u, taper, a * (0.9 + 0.4 * uMid), 3.3, uPhase + 0.3, 0.18 + 0.1 * sin(drift), gCol[0], soft);
  light += strand(q, u, taper, a * (0.85 + 0.5 * uLow), 2.7, -0.8 * uPhase + 2.2, -0.22 + 0.1 * sin(drift * 0.8 + 2.0), gCol[1], soft);
  light += strand(q, u, taper, a * (0.8 + 0.5 * uHigh), 4.1, 1.25 * uPhase + 4.1, 0.04 + 0.12 * sin(drift * 1.3 + 4.0), gCol[2], soft);
  light += strand(q, u, taper, a * 0.6, 4.9, -1.1 * uPhase + 1.0, 0.36 + 0.1 * sin(drift * 0.7 + 1.0), gCol[3], soft);
  float fil = exp(-pow(q.y / (0.01 + 0.06 * soft), 2.0)) * bell(u * 1.5);
  light += vec3(0.95, 0.96, 1.0) * fil * (0.19 + 0.56 * a) * max(0.0, 1.0 - 0.7 * soft);
  return light;
}

// Two filled translucent folds. Let the colour deepen through each
// surface, with a soft luminous transition where the two meet.
vec3 prismFront(vec2 q) {
  float x = q.x / (gAspect * 0.83);
  float index = clamp((x + 1.0) * 32.0, 0.0, 64.0);
  int i = min(63, int(index));
  float t = index - float(i);
  float w = mix(uTrace[i], uTrace[i+1], t);
  float y = mix(uFold[i], uFold[i+1], t);
  float past = mix(uFold[max(i-13,0)],uFold[max(i-12,0)],t);
  float taper = max(0.0, 1.0-x*x);
  // Open the resting folds directly into the speech silhouette.
  float activeMix = smoothstep(0.0, 0.30, uTrace[32]);
  float span = mix(0.42 + 0.04*uIdle.x, 1.0, activeMix);
  float tip = max(0.0, 1.0 - x*x/(span*span));
  float rest = (1.0-activeMix)*sqrt(tip);
  float base = max(0.0, 1.0-uTrace[32]/0.30);
  float r = (0.14 + 0.022*uIdle.x)*base*sqrt(tip) + 0.60*w + 0.03*taper;
  float lift = (0.041 + 0.19*x*uIdle.y)*rest;
  float a = (q.y - y - 0.2*w - lift) / max(r,0.02);
  float b = (q.y + 0.83*past*taper + 0.24*w + lift) / max(r,0.02);
  float edge = (0.035 + 0.063*(1.0-tip)) / max(r,0.02);
  float front = (1.0-smoothstep(1.0-edge,1.0+edge,abs(a))) * exp(-0.66*(a-0.64)*(a-0.64));
  float back = (1.0-smoothstep(1.0-edge,1.0+edge,abs(b))) * exp(-0.88*(b+0.55)*(b+0.55));
  vec3 cool = mix(gCol[0],gCol[2],smoothstep(-0.4,0.8,x));
  vec3 warm = mix(gCol[1],gCol[3],smoothstep(-0.6,0.5,x));
  float balance = x/span + 0.52*uIdle.y;
  vec3 light = cool * front * (0.86-0.42*balance) + warm * back * (0.9+0.47*balance);
  light += 0.065*(cool*exp(-0.36*a*a)+warm*exp(-0.36*b*b));
  return light * smoothstep(0.11,0.63,tip) * (0.42+1.2*uRadiance);
}

vec3 ribbonLight(vec2 q, float soft) {
  return mix(waveRibbon(q, soft), prismFront(q), uMouthMix);
}

void main() {
  vec2 frag = gl_FragCoord.xy;
  gAspect = uHalf.x / uHalf.y;
  float unit = uHalf.y;
  float pr = clamp(uPresence, 0.0, 1.0);
  float appear = smoothstep(0.0, 0.45, pr);
  float grow = 0.8 + 0.2 * pr + 0.05 * sin(3.14159 * pr);

  vec2 p0 = (frag - uCenter) / unit;
  // Keep the silhouette stationary during speech.
  vec2 p = p0 / (grow * (1.0 + 0.01 * uPress));
  float s = blobRadius(p);
  float aa = max(0.5 * fwidth(s), 0.00001);
  float inside = 1.0 - smoothstep(1.0 - aa, 1.0 + aa, s);

  gChroma = mix(0.12, 1.0, max(uReady, uThink)) * mix(1.0, 0.85, uThink);
  float ribbonGain = 0.9 + 0.35 * uEnergy;
  gGain = mix(0.55, 1.0, max(uReady, uThink)) * mix(ribbonGain, 0.85 + 0.3 * uRadiance, uMouthMix) * (1.0 + 0.12 * uEnergy);
  for (int i = 0; i < 4; i++) gCol[i] = oklch(uStrand[i].x, uStrand[i].y * gChroma, uStrand[i].z) * gGain;
  // Only the waves emit light. The rim is opaque, undithered black
  // right up to the single pixel of silhouette antialiasing.
  vec3 light = ribbonLight(p, 0.0) * (1.0 - smoothstep(0.62, 0.84, s));
  vec3 srgb = linearToSrgb(1.0 - exp(-light * 1.25));
  float a = inside * appear;
  outColor = vec4(srgb * a, a);
}
`;
