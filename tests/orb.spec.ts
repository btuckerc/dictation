import { expect, test } from "@playwright/test";

for (const fallback of [false, true]) {
  test(`Prism responds to mic levels with reduced motion (${fallback ? "Canvas" : "WebGL"})`, async ({
    page,
  }) => {
    await page.emulateMedia({ reducedMotion: "reduce" });
    await page.addInitScript((disableGPU) => {
      if (disableGPU) {
        HTMLCanvasElement.prototype.getContext = new Proxy(
          HTMLCanvasElement.prototype.getContext,
          {
            apply(target, canvas, args) {
              return args[0] === "webgl2"
                ? null
                : Reflect.apply(target, canvas, args);
            },
          },
        );
      }
      const listeners = new Map<
        string,
        Set<(event: { payload: unknown }) => void>
      >();
      Object.assign(window, {
        __TAURI_INTERNALS__: {
          transformCallback: (callback: unknown) => callback,
          invoke: async (
            cmd: string,
            args: {
              event: string;
              handler: (event: { payload: unknown }) => void;
              eventId: (event: { payload: unknown }) => void;
            },
          ) => {
            if (cmd === "get_app_settings")
              return {
                overlay_design: "orb",
                overlay_speech: "prism",
                overlay_color: "rainbow",
                overlay_shape: "capsule",
              };
            if (cmd === "plugin:event|listen") {
              if (!listeners.has(args.event))
                listeners.set(args.event, new Set());
              listeners.get(args.event)?.add(args.handler);
              return args.handler;
            }
            if (cmd === "plugin:event|unlisten")
              listeners.get(args.event)?.delete(args.eventId);
          },
        },
        __TAURI_EVENT_PLUGIN_INTERNALS__: { unregisterListener: () => {} },
      });
      window.addEventListener("mock", (event) => {
        const { name, payload } = (event as CustomEvent).detail;
        listeners.get(name)?.forEach((handler) => handler({ payload }));
      });
    }, fallback);
    await page.goto("/src/overlay/index.html");
    const orb = page.locator(
      fallback ? ".orb.fallback" : ".orb:not(.fallback)",
    );
    await expect(orb).toBeVisible();
    const send = (name: string, payload: unknown = null) =>
      page.evaluate(
        ({ name, payload }) => {
          window.dispatchEvent(
            new CustomEvent("mock", { detail: { name, payload } }),
          );
        },
        { name, payload },
      );
    await send("show-overlay", "recording");
    await expect(orb).toHaveClass(/shown/);
    await send("recording-ready");
    const idle = await orb.screenshot();
    const timer = await page.evaluate(() =>
      window.setInterval(
        () =>
          window.dispatchEvent(
            new CustomEvent("mock", {
              detail: { name: "mic-level", payload: Array(16).fill(0.8) },
            }),
          ),
        40,
      ),
    );
    await expect
      .poll(async () => idle.equals(await orb.screenshot()))
      .toBe(false);
    // The capsule is 80 x 48 inside a 128 x 104 transparent canvas.
    // Even loud speech must leave the inside edge completely black.
    for (const background of ["white", "#222"]) {
      await page.evaluate((color) => {
        document.body.style.background = color;
      }, background);
      const shot = await orb.screenshot();
      const brightest = await page.evaluate(async (png) => {
        const image = new Image();
        image.src = "data:image/png;base64," + png;
        await image.decode();
        const canvas = document.createElement("canvas");
        const ctx = canvas.getContext("2d")!;
        ctx.drawImage(image, 0, 0);
        const pixels = ctx.getImageData(0, 0, 128, 104).data;
        let max = 0;
        for (let y = 28; y < 76; y++) {
          for (let x = 24; x < 104; x++) {
            const end = Math.max(0, Math.abs(x + 0.5 - 64) - 16);
            const radius = Math.hypot(end, y + 0.5 - 52);
            if (radius < 21 || radius > 22) continue;
            const i = 4 * (128 * y + x);
            max = Math.max(max, pixels[i], pixels[i + 1], pixels[i + 2]);
          }
        }
        return max;
      }, shot.toString("base64"));
      expect(brightest).toBe(0);
    }
    await page.evaluate(() => {
      document.body.style.background = "";
    });
    await page.evaluate((id) => window.clearInterval(id), timer);
    await expect
      .poll(async () => idle.equals(await orb.screenshot()))
      .toBe(true);
    // Simulate a cold start where the first FFT packet beats the
    // recording-ready event. It must survive until the first ready draw.
    await send("hide-overlay");
    await expect(orb).not.toHaveClass(/shown/);
    await send("show-overlay", "recording");
    await expect(orb).toHaveClass(/shown/);
    await send("mic-level", Array(16).fill(0.8));
    await send("recording-ready");
    const early = await orb.screenshot();
    expect(early.equals(idle)).toBe(false);
    await send("mic-level", Array(16).fill(0));
    await expect
      .poll(async () => idle.equals(await orb.screenshot()))
      .toBe(true);
    if (!fallback) {
      await page.locator(".orb-canvas").evaluate((el: HTMLCanvasElement) => {
        const extension = el
          .getContext("webgl2")
          ?.getExtension("WEBGL_lose_context");
        if (!extension) throw new Error("Cannot exercise WebGL recovery");
        el.addEventListener(
          "webglcontextlost",
          () => {
            el.addEventListener(
              "restore-test",
              () => extension.restoreContext(),
              { once: true },
            );
          },
          { once: true },
        );
        extension.loseContext();
      });
      await expect(page.locator(".orb.fallback")).toBeVisible();
      await page.locator(".orb-canvas").dispatchEvent("restore-test");
      await expect(orb).toBeVisible();
      await expect
        .poll(async () => idle.equals(await orb.screenshot()))
        .toBe(true);
    }
    await send("show-overlay", "transcribing");
    await expect
      .poll(async () => idle.equals(await orb.screenshot()))
      .toBe(false);
    await page.emulateMedia({ reducedMotion: "no-preference" });
    const thinking = await orb.screenshot();
    await expect
      .poll(async () => thinking.equals(await orb.screenshot()))
      .toBe(false);
    await send("hide-overlay");
    await expect(orb).not.toHaveClass(/shown/);

    // A disconnected microphone cannot send a final silence packet.
    await send("show-overlay", "recording");
    await expect(orb).toHaveClass(/shown/);
    await send("overlay-design", "pill");
    await send("recording-ready");
    const center = page.locator(".swave line").nth(6);
    await expect(center).toBeAttached();
    const height = () =>
      center.evaluate(
        (line) =>
          Number(line.getAttribute("y2")) - Number(line.getAttribute("y1")),
      );
    for (const reducedMotion of ["reduce", "no-preference"] as const) {
      await page.emulateMedia({ reducedMotion });
      await send("mic-level", Array(16).fill(0.8));
      await expect.poll(height, { intervals: [15] }).toBeGreaterThan(2);
      await expect.poll(height).toBeLessThan(0.02);
    }
  });
}
