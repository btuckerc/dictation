import React, { useEffect, useRef, useState } from "react";
import { Pause, Play } from "lucide-react";
import { useTranslation } from "react-i18next";
import type {
  OverlayDesign,
  OverlayPosition,
  OverlayShape,
  OverlaySpeech,
  OverlayColor,
} from "@/bindings";
import { OrbIndicator, type OrbInput } from "@/overlay/orb/OrbIndicator";
import {
  PillWave,
  WAVE_BARS,
  WAVE_CENTER,
  updateTargets,
} from "@/overlay/PillWave";
import "@/overlay/RecordingOverlay.css";

interface PreviewProps {
  design: OverlayDesign;
  position: OverlayPosition;
  shape: OverlayShape;
  speech: OverlaySpeech;
  color: OverlayColor;
}

// A short phrase with pauses. Keep simulated levels entirely local to Settings.
function sample(t: number) {
  const envelope =
    Math.max(0, Math.min(1, Math.sin(t * 1.35) * 2 + 0.65)) *
    (0.63 + 0.27 * Math.sin(t * 13) + 0.1 * Math.sin(t * 21));
  return Array.from(
    { length: 16 },
    (_, i) => envelope * (0.65 + 0.35 * Math.sin(t * (4 + i * 0.6) + i)),
  );
}

export function OverlayPreview({
  design,
  position,
  shape,
  speech,
  color,
}: PreviewProps) {
  const { t } = useTranslation();
  const stage = useRef<HTMLDivElement>(null);
  const linesRef = useRef<(SVGLineElement | null)[]>([]);
  const input = useRef<OrbInput>({ latest: null });
  const [visible, setVisible] = useState(false);
  const [paused, setPaused] = useState(
    () => window.matchMedia("(prefers-reduced-motion: reduce)").matches,
  );
  useEffect(() => {
    const node = stage.current;
    if (!node) return;
    let inView = false;
    const update = () => setVisible(inView && !document.hidden);
    const observer = new IntersectionObserver(([entry]) => {
      inView = entry.isIntersecting;
      update();
    });
    observer.observe(node);
    document.addEventListener("visibilitychange", update);
    const query = window.matchMedia("(prefers-reduced-motion: reduce)");
    const sync = () => setPaused(query.matches);
    query.addEventListener("change", sync);
    return () => {
      observer.disconnect();
      document.removeEventListener("visibilitychange", update);
      query.removeEventListener("change", sync);
    };
  }, []);
  useEffect(() => {
    if (!visible) return;
    const targets = new Float32Array(WAVE_BARS);
    const start = performance.now();
    const draw = () => {
      const at = performance.now();
      const bands = sample(paused ? 0.12 : (at - start) / 1000);
      if (design === "orb") {
        input.current.latest = { bands, at };
        input.current.schedule?.();
      } else {
        updateTargets(bands, targets);
        linesRef.current.forEach((line, i) => {
          line?.setAttribute("y1", String(WAVE_CENTER - targets[i] / 2));
          line?.setAttribute("y2", String(WAVE_CENTER + targets[i] / 2));
        });
      }
    };
    draw();
    if (paused) return;
    const timer = window.setInterval(draw, 1000 / 30);
    return () => window.clearInterval(timer);
  }, [visible, paused, design, shape, speech, color]);
  const Icon = paused ? Play : Pause;
  return (
    <div className="p-4">
      <div className="flex items-center justify-between mb-2">
        <span className="text-sm font-medium">
          {t("settings.overlay.preview")}
        </span>
        <div className="flex gap-2 items-center text-xs text-mid-gray">
          {t("settings.overlay.sample")}
          <button
            type="button"
            className="rounded-full p-1.5 hover:bg-mid-gray/15"
            aria-label={t(
              paused ? "settings.overlay.play" : "settings.overlay.pause",
            )}
            onClick={() => setPaused(!paused)}
          >
            <Icon size={14} />
          </button>
        </div>
      </div>
      <div
        ref={stage}
        className="relative flex h-36 justify-center overflow-hidden rounded-xl"
        style={{
          background:
            "radial-gradient(ellipse at 15% 125%, #79c5ce, transparent 65%), radial-gradient(ellipse at 95% -30%, #cbafeb, transparent 65%), linear-gradient(125deg,#475c8c,#798bc7 55%,#55548b)",
        }}
        aria-hidden="true"
      >
        <div
          className="absolute pointer-events-none"
          style={{ [position]: design === "orb" ? -8 : 16 }}
        >
          {visible &&
            (design === "orb" ? (
              <OrbIndicator
                input={input.current}
                visible
                listening
                ready
                working={false}
                processing={false}
                label={t("settings.overlay.preview")}
                speech={speech}
                color={color}
                shape={shape}
                paused={paused}
              />
            ) : (
              <div className="scard">
                <div className="sbase">
                  <PillWave linesRef={linesRef} working={false} captureReady />
                </div>
              </div>
            ))}
        </div>
      </div>
    </div>
  );
}
