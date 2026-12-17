import type { OrbFrame } from "./orbMotion";
import type { OrbPalette } from "./orbPalette";

// A second canvas stays available even when WebGL has claimed the first
// canvas and then failed to compile, or while its context is being restored.
export function drawFallback(
  ctx: CanvasRenderingContext2D,
  f: OrbFrame,
  palette: OrbPalette,
) {
  const { width, height } = ctx.canvas;
  ctx.clearRect(0, 0, width, height);
  ctx.save();
  ctx.translate(width / 2, height / 2);
  ctx.scale(width / 80, height / 48);
  ctx.globalCompositeOperation = "lighter";
  ctx.lineCap = "round";
  ctx.shadowBlur = height / 28;
  ctx.beginPath();
  ctx.ellipse(0, 0, 34, 19, 0, 0, Math.PI * 2);
  ctx.clip();
  const { strands } = palette;
  ctx.shadowColor = "rgba(120,155,255,0.5)";

  const level = Math.min(1, f.trace[32] / 0.3);
  const active = level * level * (3 - 2 * level);
  const span = 1 - (0.58 - 0.04 * f.idleBreath) * (1 - active);
  for (const front of [true, false]) {
    const gradient = ctx.createLinearGradient(-33 * span, 0, 33 * span, 0);
    gradient.addColorStop(0.032, "transparent");
    (front ? [0, 6] : [3, 9]).forEach((stop, i) => {
      gradient.addColorStop(
        0.28 + 0.44 * i,
        `oklch(${strands[stop]} ${strands[stop + 1]} ${strands[stop + 2]})`,
      );
    });
    gradient.addColorStop(0.968, "transparent");
    ctx.globalAlpha =
      (0.35 + f.radiance * 0.53) * (1 + (front ? -0.25 : 0.25) * f.idleDrift);
    ctx.fillStyle = gradient;
    ctx.beginPath();
    for (const side of [1, -1]) {
      for (let j = 0; j <= 64; j++) {
        const i = side === 1 ? j : 64 - j;
        const x = i / 32 - 1;
        const w = f.trace[i];
        const tip = Math.sqrt(Math.max(0, 1 - (x * x) / (span * span)));
        const lift = (0.041 + 0.19 * x * f.idleDrift) * (1 - active) * tip;
        const y = front
          ? f.fold[i] + 0.2 * w + lift
          : -0.83 * f.fold[Math.max(0, i - 13)] * (1 - x * x) - 0.24 * w - lift;
        const r =
          (0.14 + 0.022 * f.idleBreath) * (1 - level) * tip +
          0.6 * w +
          0.03 * (1 - x * x);
        ctx.lineTo(33 * x, -24 * (y + side * r));
      }
    }
    ctx.fill();
  }
  ctx.restore();
}
