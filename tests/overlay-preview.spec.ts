import { test, expect } from "@playwright/test";

test("overlay preview follows design, shape, placement and visibility", async ({
  page,
}) => {
  await page.setViewportSize({ width: 690, height: 760 });
  await page.goto("/tests/fixtures/presets.html?scenario=preview");
  const choose = async (current: string, next: string) => {
    await page.getByRole("button", { name: current, exact: true }).click();
    await page.getByRole("button", { name: next, exact: true }).click();
  };
  await expect(page.locator(".swave line")).toHaveCount(13);
  await choose("Static Pill", "Dynamic Orb");
  await expect(page.locator(".orb.capsule")).toBeVisible();
  await choose("Capsule", "Circle");
  await choose("Ribbon", "Prism");
  await choose("Rainbow", "Accent");
  const orb = page.locator(".orb.circle");
  const y = (await orb.boundingBox())!.y;
  await choose("Bottom", "Top");
  await expect.poll(async () => (await orb.boundingBox())!.y).toBeLessThan(y);
  await page.getByRole("button", { name: "Pause preview" }).click();
  await expect(
    page.getByRole("button", { name: "Play preview" }),
  ).toBeVisible();
  await page.getByRole("checkbox").first().click();
  await expect(orb).toHaveCount(0);
});

test("Reduce Motion starts the simulated preview paused", async ({ page }) => {
  await page.emulateMedia({ reducedMotion: "reduce" });
  await page.goto("/tests/fixtures/presets.html?scenario=preview");
  await expect(
    page.getByRole("button", { name: "Play preview" }),
  ).toBeVisible();
  await page.getByRole("button", { name: "Play preview" }).click();
  await expect(
    page.getByRole("button", { name: "Pause preview" }),
  ).toBeVisible();
});
