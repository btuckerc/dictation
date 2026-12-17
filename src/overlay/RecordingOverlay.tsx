import { listen } from "@tauri-apps/api/event";
import React, { useEffect, useLayoutEffect, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import "./RecordingOverlay.css";
import { commands, events } from "@/bindings";
import type {
  OverlayColor,
  OverlayDesign,
  OverlayShape,
  OverlaySpeech,
  StreamPhase,
  StreamTextEvent,
  StreamWorkKind,
} from "@/bindings";
import i18n, { syncLanguageFromSettings } from "@/i18n";
import { getLanguageDirection } from "@/lib/utils/rtl";
import { LEVEL_TIMEOUT_MS } from "./orb/orbMotion";
import { OrbIndicator, type OrbInput } from "./orb/OrbIndicator";

type OverlayState = "recording" | "streaming" | "transcribing" | "processing";

import {
  PillWave,
  WAVE_BARS,
  WAVE_CENTER,
  MAX_HEIGHT,
  RESTING_HEIGHT,
  updateTargets,
} from "./PillWave";
const RecordingOverlay: React.FC = () => {
  const { t } = useTranslation();
  const [isVisible, setIsVisible] = useState(false);
  const [state, setState] = useState<OverlayState>("recording");
  // `Stream::play()` returning does not mean hardware callbacks are flowing.
  // Stay visually in an arming state until the backend processes the first
  // actual microphone sample chunk.
  const [captureReady, setCaptureReady] = useState(false);
  const [isMounted, setIsMounted] = useState(false);
  const linesRef = useRef<(SVGLineElement | null)[]>([]);
  const hideTimerRef = useRef<number>();
  const [streamText, setStreamText] = useState<StreamTextEvent>({
    committed: "",
    tentative: "",
  });
  const [phase, setPhase] = useState<StreamPhase>("listening");
  const [workKind, setWorkKind] = useState<StreamWorkKind>("transcribing");
  const [elapsed, setElapsed] = useState(0);
  // Bumped on each new streaming session so the Live card remounts fresh (replays
  // the pop-in, and never animates in from the previous panel's open size).
  const [session, setSession] = useState(0);
  // Overlay placement (top vs bottom of the screen). The Live panel grows downward
  // from a top overlay (oldest line under the pill) and upward from a bottom one.
  const [position, setPosition] = useState<"top" | "bottom">("bottom");
  // True once live text overflows the cap. A top overlay fades its top edge only
  // while overflowing, so the resting first line stays crisp flush under the pill.
  const [overflowing, setOverflowing] = useState(false);
  // Which "Parakeet" indicator to draw. Read once at startup and pushed by the
  // backend on change, so a show never paints a frame of the other design.
  const [design, setDesign] = useState<OverlayDesign>("pill");
  const orbInput = useRef<OrbInput>({ latest: null });
  const designRef = useRef<OverlayDesign>("pill");
  // The orb's light: how it moves while speaking and which colours it uses.
  const [speech, setSpeech] = useState<OverlaySpeech>("ribbon");
  const [color, setColor] = useState<OverlayColor>("rainbow");
  const [shape, setShape] = useState<OverlayShape>("capsule");

  // Live-text scroll-back: the text region sticks to the newest line while pinned.
  const capRef = useRef<HTMLDivElement>(null);
  const pinnedRef = useRef(true);
  const direction = getLanguageDirection(i18n.language);

  useEffect(() => {
    const targets = new Float32Array(WAVE_BARS).fill(RESTING_HEIGHT);
    const heights = new Float32Array(WAVE_BARS).fill(RESTING_HEIGHT);
    const velocities = new Float32Array(WAVE_BARS);
    const media = window.matchMedia("(prefers-reduced-motion: reduce)");
    let frame: number | undefined;
    let lastFrame = 0;
    let visible = false;
    let listening = false;
    let ready = false;
    let disposed = false;

    const paint = () => {
      for (let i = 0; i < WAVE_BARS; i++) {
        const line = linesRef.current[i];
        if (!line) continue;
        line.setAttribute("y1", String(WAVE_CENTER - heights[i] / 2));
        line.setAttribute("y2", String(WAVE_CENTER + heights[i] / 2));
      }
    };
    const stop = () => {
      if (frame !== undefined) cancelAnimationFrame(frame);
      frame = undefined;
      lastFrame = 0;
    };
    const animate = (now: number) => {
      frame = undefined;
      if (!visible || disposed) return;
      const elapsed = lastFrame
        ? Math.max(1, Math.min(64, now - lastFrame))
        : 16;
      lastFrame = now;
      // Small fixed-bound steps keep the spring stable across refresh rates
      // and delayed frames. Only 13 strokes; no physics library or idle loop.
      // Rise near-critically damped (snappy, no wobble); fall a touch slower
      // so strokes glide between the ~23 Hz level frames.
      const steps = Math.ceil(elapsed / 8);
      const dt = elapsed / steps / 1000;
      let settling = false;
      for (let i = 0; i < WAVE_BARS; i++) {
        let height = heights[i];
        let velocity = velocities[i];
        for (let step = 0; step < steps; step++) {
          const rising = targets[i] > height;
          const stiffness = rising ? 700 : 130;
          const damping = rising ? 42 : 21;
          velocity +=
            ((targets[i] - height) * stiffness - velocity * damping) * dt;
          height += velocity * dt;
          if (height < RESTING_HEIGHT || height > MAX_HEIGHT) {
            height = Math.max(RESTING_HEIGHT, Math.min(MAX_HEIGHT, height));
            velocity = 0;
          }
        }
        if (Math.abs(targets[i] - height) < 0.02 && Math.abs(velocity) < 0.05) {
          height = targets[i];
          velocity = 0;
        } else settling = true;
        heights[i] = height;
        velocities[i] = velocity;
      }
      paint();
      if (settling) frame = requestAnimationFrame(animate);
      else lastFrame = 0;
    };
    const schedule = () => {
      if (!visible || disposed) return;
      if (media.matches) {
        stop();
        heights.set(targets);
        velocities.fill(0);
        paint();
      } else if (frame === undefined) {
        frame = requestAnimationFrame(animate);
      }
    };
    let pillExpiry: number | undefined;
    const reset = () => {
      clearTimeout(pillExpiry);
      stop();
      targets.fill(RESTING_HEIGHT);
      heights.fill(RESTING_HEIGHT);
      velocities.fill(0);
      paint();
    };
    const settle = () => {
      clearTimeout(pillExpiry);
      targets.fill(RESTING_HEIGHT);
      schedule();
    };
    media.addEventListener("change", schedule);

    const applyDesign = (next: OverlayDesign | undefined | null) => {
      const value: OverlayDesign = next === "orb" ? "orb" : "pill";
      designRef.current = value;
      setDesign(value);
    };
    const applyLook = (
      nextSpeech: OverlaySpeech | undefined | null,
      nextColor: OverlayColor | undefined | null,
      nextShape: OverlayShape | undefined | null,
    ) => {
      setSpeech(nextSpeech === "prism" ? "prism" : "ribbon");
      setColor(nextColor === "accent" ? "accent" : "rainbow");
      setShape(nextShape === "circle" ? "circle" : "capsule");
    };

    const setupEventListeners = async () => {
      const unlistenDesign = await listen<OverlayDesign>(
        "overlay-design",
        ({ payload }) => applyDesign(payload),
      );
      const unlistenLook = await listen<{
        speech: OverlaySpeech;
        color: OverlayColor;
        shape: OverlayShape;
      }>("overlay-look", ({ payload }) =>
        applyLook(payload.speech, payload.color, payload.shape),
      );
      const unlistenShow = await listen<OverlayState>(
        "show-overlay",
        async ({ payload }) => {
          if (disposed) return;
          orbInput.current.latest = null;
          visible = true;
          listening = payload === "recording" || payload === "streaming";
          if (listening) {
            ready = false;
            setCaptureReady(false);
            reset();
            setStreamText({ committed: "", tentative: "" });
          } else settle();
          setState(payload);
          if (payload === "streaming") {
            setPhase("listening");
            setWorkKind("transcribing");
            setElapsed(0);
            setSession((s) => s + 1);
          }
          clearTimeout(hideTimerRef.current);
          setIsMounted(true);
          setIsVisible(true);
          await syncLanguageFromSettings();
          try {
            const settings = await commands.getAppSettings();
            if (!disposed && settings.status === "ok") {
              applyDesign(settings.data.overlay_design);
              applyLook(
                settings.data.overlay_speech,
                settings.data.overlay_color,
                settings.data.overlay_shape,
              );
              setPosition(
                settings.data.overlay_position === "top" ? "top" : "bottom",
              );
            }
          } catch {
            // Keep the previous/default placement if settings can't be read.
          }
        },
      );
      const unlistenHide = await listen("hide-overlay", () => {
        orbInput.current.latest = null;
        clearTimeout(pillExpiry);
        visible = false;
        listening = false;
        ready = false;
        stop();
        setIsVisible(false);
        setCaptureReady(false);
        clearTimeout(hideTimerRef.current);
        hideTimerRef.current = window.setTimeout(
          () => setIsMounted(false),
          180,
        );
      });
      const updatePill = (payload: number[], age = 0) => {
        clearTimeout(pillExpiry);
        if (payload.some((level) => level > 0)) {
          pillExpiry = window.setTimeout(settle, LEVEL_TIMEOUT_MS - age);
        }
        if (updateTargets(payload, targets)) schedule();
      };
      const unlistenReady = await listen("recording-ready", () => {
        if (disposed || !visible || !listening) return;
        ready = true;
        setElapsed(0);
        setCaptureReady(true);
        const early = orbInput.current.latest;
        if (early && designRef.current === "pill") {
          orbInput.current.latest = null;
          const age = performance.now() - early.at;
          if (age <= LEVEL_TIMEOUT_MS) updatePill(early.bands, age);
        }
      });
      const unlistenLevel = await listen<number[]>(
        "mic-level",
        ({ payload }) => {
          if (!visible || !listening || disposed) return;
          // A spectrum may arrive before the main-thread ready event.
          // Keep only the newest sample and paint it once capture is ready.
          if (!ready || designRef.current === "orb") {
            orbInput.current.latest = { bands: payload, at: performance.now() };
            if (ready) orbInput.current.schedule?.();
          } else updatePill(payload);
        },
      );
      const unlistenStream = await events.streamTextEvent.listen(
        ({ payload }) => {
          setStreamText(payload);
        },
      );
      const unlistenPhase = await events.streamPhaseEvent.listen(
        ({ payload }) => {
          listening = payload.phase === "listening";
          setPhase(payload.phase);
          if (payload.kind) setWorkKind(payload.kind);
          if (!listening) {
            orbInput.current.latest = null;
            settle();
          }
        },
      );
      try {
        const settings = await commands.getAppSettings();
        if (!disposed && settings.status === "ok") {
          applyDesign(settings.data.overlay_design);
          applyLook(
            settings.data.overlay_speech,
            settings.data.overlay_color,
            settings.data.overlay_shape,
          );
          setPosition(
            settings.data.overlay_position === "top" ? "top" : "bottom",
          );
        }
      } catch {
        // Keep the default design until the first show re-reads settings.
      }
      return () => {
        unlistenDesign();
        unlistenLook();
        unlistenShow();
        unlistenHide();
        unlistenReady();
        unlistenLevel();
        unlistenStream();
        unlistenPhase();
      };
    };
    let cleanup: (() => void) | undefined;
    void setupEventListeners().then((unlisten) => {
      if (disposed) unlisten();
      else cleanup = unlisten;
    });
    return () => {
      clearTimeout(pillExpiry);
      disposed = true;
      stop();
      cleanup?.();
      media.removeEventListener("change", schedule);
      clearTimeout(hideTimerRef.current);
    };
  }, []);

  // Elapsed capture timer starts only once microphone samples are flowing.
  useEffect(() => {
    if (
      state !== "streaming" ||
      phase === "working" ||
      !isVisible ||
      !captureReady
    )
      return;
    const id = setInterval(() => setElapsed((e) => e + 1), 1000);
    return () => clearInterval(id);
  }, [state, phase, isVisible, captureReady]);

  // Stick to the bottom as text streams in — but only while pinned, so a user who
  // has scrolled up to read history isn't yanked back down by the next chunk.
  useLayoutEffect(() => {
    const el = capRef.current;
    if (!el) return;
    // Fade the top edge only once text actually overflows the cap.
    setOverflowing(el.scrollHeight > el.clientHeight + 1);
    if (pinnedRef.current) el.scrollTop = el.scrollHeight;
  }, [streamText]);

  // Each fresh streaming session starts pinned to the bottom, fade cleared.
  useEffect(() => {
    pinnedRef.current = true;
    setOverflowing(false);
  }, [session]);

  // The orb stays mounted while hidden so its GPU program compiles once; it
  // runs no frame loop until the next show.
  if (!isMounted && design !== "orb") return null;

  // Re-pin when the user is within ~a line of the bottom; unpin otherwise.
  const handleStreamScroll = () => {
    const el = capRef.current;
    if (!el) return;
    pinnedRef.current = el.scrollHeight - el.scrollTop - el.clientHeight <= 16;
  };

  const fmtTime = (s: number) =>
    `${Math.floor(s / 60)}:${String(s % 60).padStart(2, "0")}`;

  const working =
    state === "transcribing" ||
    state === "processing" ||
    (state === "streaming" && phase === "working");
  const statusLabel = working
    ? t(
        state === "processing" ||
          (state === "streaming" && workKind === "polishing")
          ? "overlay.processing"
          : "overlay.transcribing",
      )
    : t(captureReady ? "overlay.listening" : "overlay.starting");
  const hasText =
    streamText.committed.length > 0 || streamText.tentative.length > 0;

  // Live transcript region, shared by the pill panel and the orb's text card.
  const liveText = (
    <div className="stext">
      <div className="stext-clip">
        <div
          className={`stext-cap ${overflowing ? "overflowing" : ""}`}
          ref={capRef}
          onScroll={handleStreamScroll}
        >
          <p>
            <span className="committed">
              {streamText.committed ? streamText.committed + " " : ""}
            </span>
            <span className="tentative">{streamText.tentative}</span>
            {/* The indicator conveys work after capture finishes. */}
            {!working && <span className="scaret" />}
          </p>
        </div>
      </div>
    </div>
  );

  // ---- Dynamic Orb: the glass orb, with live text in a card above it ----
  if (design === "orb") {
    return (
      <div dir={direction} className={`ov-stage orb-stage ${position}`}>
        {isMounted && state === "streaming" && (
          <div
            key={session}
            className={`orb-card ${hasText ? "open" : ""} ${
              isVisible ? "" : "leaving"
            }`}
          >
            {liveText}
          </div>
        )}
        <OrbIndicator
          input={orbInput.current}
          visible={isVisible}
          listening={
            !working && (state === "recording" || state === "streaming")
          }
          ready={captureReady}
          working={working}
          processing={
            state === "processing" ||
            (state === "streaming" && working && workKind === "polishing")
          }
          label={statusLabel}
          speech={speech}
          color={color}
          shape={shape}
        />
      </div>
    );
  }

  // ---- Shared building blocks (one visual language for every overlay form) ----
  const waveform = (
    <PillWave
      linesRef={linesRef}
      working={working}
      captureReady={captureReady}
    />
  );
  // The waveform is the recording indicator; no redundant dot or close control.
  // Cancellation stays on the configured global shortcut (Escape by default).
  const indicatorRow = (
    <div className="sbase" role="status" aria-label={statusLabel}>
      {waveform}
      {state === "streaming" && hasText && (
        <span className="stimer">{fmtTime(elapsed)}</span>
      )}
    </div>
  );

  // ---- Live overlay: a pill that sculpts open into a panel ----
  if (state === "streaming") {
    // Keep the panel open whenever there's text — even while finalizing — so the
    // transcript stays put above the busy waveform instead of collapsing and
    // squishing the text mid-stream.

    return (
      <div dir={direction} className={`ov-stage ${position}`}>
        <div
          key={session}
          className={`scard ${hasText ? "open" : ""} ${
            isVisible ? "" : "leaving"
          }`}
        >
          {liveText}
          {indicatorRow}
        </div>
      </div>
    );
  }

  // Keep the same card and waveform mounted through release: only the bars
  // settle into a travelling dot pulse, with no label or geometry change.

  return (
    <div dir={direction} className={`ov-stage ${position}`}>
      <div className={`scard ${isVisible ? "" : "leaving"}`}>
        {indicatorRow}
      </div>
    </div>
  );
};

export default RecordingOverlay;
