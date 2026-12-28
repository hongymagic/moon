import AxeBuilder from "@axe-core/playwright";
import { expect, test } from "@playwright/test";
import type { Locator, Page } from "@playwright/test";

async function center(locator: Locator) {
  await locator.evaluate((node) => node.scrollIntoView({ block: "center", behavior: "instant" }));
}

async function bounds(locator: Locator) {
  const box = await locator.boundingBox();
  if (!box) throw new Error("Expected a visible window.");
  return box;
}

test("installer and ZIP links survive without JavaScript and use the stable assets", async ({
  browser,
  request,
}) => {
  const context = await browser.newContext({ javaScriptEnabled: false });
  const page = await context.newPage();
  await page.goto("/#quick-start");
  for (const [name, path, asset] of [
    ["Download x64", "/download", "x64-setup.exe"],
    ["Download Arm64", "/download?arch=arm64", "arm64-setup.exe"],
    ["x64 ZIP", "/download?format=zip", "x64.zip"],
    ["Arm64 ZIP", "/download?arch=arm64&format=zip", "arm64.zip"],
  ]) {
    const link = page.getByRole("link", { name, exact: true });
    await expect(link).toBeVisible();
    await expect(link).toHaveAttribute("href", path);
    const response = await request.get(path, { maxRedirects: 0 });
    expect(response.status()).toBe(307);
    expect(response.headers().location).toBe(
      "https://github.com/hongymagic/moon/releases/latest/download/moon-windows-" + asset,
    );
    expect(response.headers()["cache-control"]).toContain("no-store");
  }
  await page.getByText("How do I get started?").click();
  await expect(page.getByRole("link", { name: "Read the installation guide" })).toBeVisible();
  await context.close();
});

test("scrolling selects the desktop, preserves layouts and carries pinned notes", async ({
  page,
}) => {
  await page.goto("/");
  const preview = page.locator("#features [data-board]:visible");
  await center(page.locator("#tiling"));
  await expect(preview).toHaveAttribute("data-board", "Photo");
  await page.getByRole("button", { name: "Stack", exact: true }).click();
  const stacked = preview.locator('[data-layout="rows"] > div');
  await expect(stacked).toHaveCount(2);
  const photo = await bounds(stacked.first());
  const notes = await bounds(stacked.last());
  expect(notes.y).toBeGreaterThan(photo.y + photo.height);
  expect(notes.x).toBeCloseTo(photo.x);

  await center(page.locator("#workspaces"));
  await expect(preview).toHaveAttribute("data-board", "Code");
  await page.getByRole("button", { name: /Alt .*1 Photo/ }).click();
  await expect(stacked).toHaveCount(2);
  await page.getByRole("button", { name: /Alt .*1 Photo/ }).press("Alt+2");
  await expect(preview).toHaveAttribute("data-board", "Code");
  await center(page.locator("#scratchpad"));
  const pin = preview.locator('[data-floating="true"]');
  await expect(pin).toBeVisible();
  const before = await bounds(pin);
  await page.getByRole("button", { name: "Switch to Code" }).click();
  await expect(preview).toHaveAttribute("data-board", "Code");
  expect(await bounds(pin)).toEqual(before);
  await page.getByRole("button", { name: "Stash notes" }).click();
  await expect(pin).toHaveCount(0);
  await page.getByRole("button", { name: "Show notes" }).click();
  await expect(pin).toBeVisible();
  await page.getByRole("button", { name: "Switch to Photo" }).click();
  await expect(pin).toHaveCount(0);
  await page.getByRole("button", { name: "Show notes" }).click();
  await page.getByRole("button", { name: "Pin notes" }).click();
  await expect(page.locator("#scratchpad").getByRole("status")).toContainText("pinned");
});

test("a workspace preview follows edits without switching workspaces", async ({ page }) => {
  await page.goto("/#navigation");
  const tour = page.locator("#navigation");
  const move = tour.getByRole("button", { name: "3 Move" });
  await move.click();
  await tour.getByRole("button", { name: "Stack", exact: true }).click();
  await tour.getByRole("button", { name: "1 Tile" }).click();
  await move.hover();
  const map = move.locator("[data-stacked=true]");
  await expect(map).toHaveCount(2);
  expect((await bounds(map.last())).y).toBeGreaterThan((await bounds(map.first())).y);
  await expect(tour.getByRole("status")).toContainText("Workspace 1");
  await page.keyboard.press("Escape");
  await expect(map).toHaveCount(0);
});

test("playground shortcuts only apply inside the demo and preserve each lesson", async ({
  page,
}) => {
  await page.goto("/");
  const tour = page.locator("#navigation");
  const status = tour.getByRole("status");
  await page.keyboard.press("Alt+2");
  await expect(status).toContainText("Workspace 1");
  await page.getByRole("link", { name: "Try the demo" }).click();
  await expect(tour).toBeFocused();
  await tour.getByRole("button", { name: "Open Field notes" }).click();
  await expect(status).toContainText("Field notes has focus");
  await tour.getByRole("button", { name: "Move guide right" }).click();
  await page.keyboard.press("Alt+2");
  await page.keyboard.press("Alt+l");
  await expect(status).toContainText("Terminal has focus");
  await page.keyboard.press("Alt+3");
  await page.keyboard.press("Alt+Shift+ArrowRight");
  await expect(status).toContainText("Tiled at the right.");
  await page.keyboard.press("Control+Alt+z");
  await expect(status).toContainText("Tiled at the left.");
  await page.keyboard.press("Alt+4");
  await page.keyboard.press("Alt+Shift+Space");
  await expect(status).toContainText("Floating.");
  await page.keyboard.press("Alt+1");
  await expect(status).toContainText("Field notes has focus");
  await expect(tour.getByRole("button", { name: "Move guide left" })).toBeVisible();
  await tour.getByRole("button", { name: "Reset playground" }).click();
  await expect(status).toContainText("One window open.");
});

async function startDrag(page: Page, y: number) {
  const apps = page.locator("#workspace-3 article");
  const source = await bounds(apps.first().getByRole("button"));
  const target = await bounds(apps.last());
  await page.mouse.move(source.x + source.width / 2, source.y + source.height / 2);
  await page.mouse.down();
  await page.mouse.move(target.x + target.width / 2, target.y + target.height * y, { steps: 8 });
}

test("drag cancels with Escape, previews a split and commits the same frame", async ({ page }) => {
  await page.goto("/#navigation");
  const tour = page.locator("#navigation");
  await tour.getByRole("button", { name: "3 Move" }).click();
  const tile = page.locator("#workspace-3 article").first();
  await center(tile);
  const initial = await bounds(tile);
  const title = tile.getByRole("button");
  await page.locator("#workspace-3 article").last().getByRole("button").click();
  await expect(title).toHaveAttribute("aria-pressed", "false");
  await startDrag(page, 0.5);
  await expect(tour.getByText("Swap", { exact: true })).toBeVisible();
  await page.keyboard.press("Escape");
  await page.mouse.up();
  expect(await bounds(tile)).toEqual(initial);
  await expect(title).toHaveAttribute("aria-pressed", "false");
  await expect(tour.getByRole("button", { name: "Undo" })).toBeDisabled();
  await title.press("Enter");
  await expect(title).toHaveAttribute("aria-pressed", "true");

  await startDrag(page, 0.9);
  const preview = await bounds(tour.getByText("Split below").locator(".."));
  await page.mouse.up();
  expect(await bounds(tile)).toEqual(preview);
  await tour.getByRole("button", { name: "Undo" }).click();
  expect(await bounds(tile)).toEqual(initial);
  await startDrag(page, 0.5);
  await page.mouse.up();
  expect((await bounds(tile)).x).toBeGreaterThan(initial.x);
});

test("Settings opens the selected screenshot and direct links reach the guides", async ({
  page,
}) => {
  await page.goto("/#settings");
  const settings = page.locator("#settings");
  for (const name of ["Appearance", "Shortcuts", "Overview"]) {
    await settings.getByRole("button", { name: new RegExp("^" + name) }).click();
    const link = settings.getByRole("link", { name: new RegExp("Open " + name) });
    await expect(link).toBeVisible();
    const opened = page.waitForEvent("popup");
    await link.click();
    const screenshot = await opened;
    await expect(screenshot).toHaveURL(new RegExp("/screens/" + name.toLowerCase() + ".webp$"));
    await expect(screenshot.locator("img")).toHaveJSProperty("naturalWidth", 1680);
    await screenshot.close();
  }
  await page.getByRole("link", { name: "Shortcuts", exact: true }).click();
  await expect(page.locator("#shortcuts h2")).toBeInViewport();
  await page.goBack();
  await expect(page.locator("#settings h2")).toBeInViewport();
  await page.getByRole("link", { name: "Download", exact: true }).click();
  await expect(page.getByRole("link", { name: "Download Arm64" })).toBeInViewport();
  await page.getByText("How do I update an older installation?").click();
  await expect(page.getByRole("link", { name: "Upgrade instructions" })).toBeVisible();
});

test("the header moon follows page progress in both directions", async ({ page }) => {
  await page.emulateMedia({ reducedMotion: "no-preference" });
  await page.goto("/");
  const moon = page.getByRole("link", { name: "Moon home" }).locator("span");
  const angle = () =>
    moon.evaluate((node) => {
      const value = getComputedStyle(node).getPropertyValue("--moon-phase");
      return Number.parseFloat(value);
    });
  // The page starts and ends on the same crescent, one full orbit apart.
  for (const [progress, degrees] of [
    [0, -60],
    [0.08, 0],
    [0.29, 90],
    [0.5, 180],
    [0.875, 270],
    [1, 300],
    [0.5, 180],
    [0, -60],
  ]) {
    await page.evaluate((fraction) => {
      const top = fraction * (document.documentElement.scrollHeight - window.innerHeight);
      window.scrollTo({ top, behavior: "instant" });
    }, progress);
    await expect.poll(angle).toBeCloseTo(degrees, 0);
  }
});

test("parallax follows scroll and turns off completely with reduced motion", async ({ page }) => {
  await page.emulateMedia({ reducedMotion: "no-preference" });
  await page.goto("/");
  const orbit = page.locator("#main > section").first().locator("svg[viewBox='0 0 1000 1000']");
  const shadow = page.locator("main img[fetchpriority=high] + div");
  await page.evaluate(() => window.scrollTo({ top: window.innerHeight / 2, behavior: "instant" }));
  if (await page.evaluate(() => CSS.supports("animation-timeline: view()"))) {
    await expect(orbit).not.toHaveCSS("transform", "none");
    await expect(shadow).toHaveCSS("opacity", "0.975");
  }
  await page.emulateMedia({ reducedMotion: "reduce" });
  await expect(orbit).toHaveCSS("transform", "none");
  await expect(shadow).toHaveCSS("animation-name", "none");
  const moon = page.getByRole("link", { name: "Moon home" }).locator("span");
  await expect(moon).toHaveCSS("background-image", /icon\.svg/);
  await expect(moon).toHaveCSS("animation-name", "none");
  await expect(page.locator("html")).toHaveCSS("scroll-behavior", "auto");
  await expect(page.locator("#features h2").first()).toBeVisible();
});

for (const width of [390, 1366]) {
  test("accessible reading order and controls at " + width + "px", async ({ page }) => {
    await page.setViewportSize({ width, height: 844 });
    await page.goto("/");
    const report = await new AxeBuilder({ page }).analyze();
    expect(
      report.violations.map(({ id, nodes }) => [id, nodes.map(({ target }) => target)]),
    ).toEqual([]);
  });
}

test.describe("Touch and narrow screens", () => {
  test.use({ viewport: { width: 390, height: 844 }, hasTouch: true });

  test("a delayed web font does not move the moon or wrap the download actions", async ({
    page,
  }) => {
    let release!: () => void;
    const gate = new Promise<void>((resolve) => {
      release = resolve;
    });
    await page.route("**/*.woff2", async (route) => {
      await gate;
      await route.continue();
    });
    await page.goto("/", { waitUntil: "domcontentloaded" });
    const moon = page.locator("main img[fetchpriority=high]");
    const download = page.getByRole("link", { name: "Download for Windows" });
    const demo = page.getByRole("link", { name: "Try the demo" });
    const before = await bounds(moon);
    expect(Math.abs((await bounds(download)).y - (await bounds(demo)).y)).toBeLessThan(2);
    release();
    await page.evaluate(() => document.fonts.ready);
    expect(await bounds(moon)).toEqual(before);
    expect(Math.abs((await bounds(download)).y - (await bounds(demo)).y)).toBeLessThan(2);
  });

  test("menu closes on Escape and after a selection, with usable touch controls", async ({
    page,
  }) => {
    await page.goto("/");
    const open = page.getByRole("button", { name: "Open navigation" });
    const menu = page.getByRole("navigation", { name: "Mobile" });
    await open.tap();
    await expect(menu).toBeVisible();
    await page.keyboard.press("Escape");
    await expect(menu).toBeHidden();
    await open.tap();
    await menu.getByRole("link", { name: "Playground" }).tap();
    await expect(menu).toBeHidden();
    await expect(page.locator("#playground-title")).toBeInViewport();
    await page.getByRole("button", { name: "Open Field notes" }).tap();
    await page.getByRole("button", { name: "Move", exact: true }).tap();
    await page.locator("#navigation").getByRole("button", { name: "Stack" }).tap();
    await expect(page.locator("#navigation").getByRole("status")).toContainText(
      "Tiled at the top.",
    );
  });

  test("a horizontal swipe switches lessons, while a title bar drag moves a tile", async ({
    page,
    browserName,
  }) => {
    test.skip(
      browserName !== "chromium",
      "A continuous touch path requires Chromium’s DevTools protocol",
    );
    const input = await page.context().newCDPSession(page);
    async function drag(x: number, y: number, toX: number, toY: number) {
      await input.send("Input.dispatchTouchEvent", { type: "touchStart", touchPoints: [{ x, y }] });
      for (let i = 1; i <= 8; i++) {
        await input.send("Input.dispatchTouchEvent", {
          type: "touchMove",
          touchPoints: [{ x: x + ((toX - x) * i) / 8, y: y + ((toY - y) * i) / 8 }],
        });
      }
      await input.send("Input.dispatchTouchEvent", { type: "touchEnd", touchPoints: [] });
    }

    await page.goto("/#navigation");
    const status = page.locator("#navigation").getByRole("status");
    const photo = await bounds(page.locator("#workspace-1 article").first());
    const middle = photo.y + photo.height / 2;
    await drag(photo.x + photo.width - 24, middle, photo.x + 24, middle);
    await expect(status).toContainText("Workspace 2");
    await drag(photo.x + photo.width - 24, middle, photo.x + 24, middle);
    await expect(status).toContainText("Workspace 3");
    const apps = page.locator("#workspace-3 article");
    const source = await bounds(apps.first().getByRole("button"));
    const target = await bounds(apps.last());
    await drag(
      source.x + source.width / 2,
      source.y + 12,
      target.x + target.width / 2,
      target.y + target.height * 0.9,
    );
    await expect(status).toContainText("Tiled at the bottom.");
  });

  test("every chapter fits narrow and tablet screens", async ({ page }) => {
    await page.goto("/");
    for (const width of [320, 375, 768, 855, 1024]) {
      await page.setViewportSize({ width, height: 740 });
      expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBe(width);
      for (const id of ["features", "navigation", "shortcuts", "settings", "updates", "download"]) {
        const box = await bounds(page.locator("#" + id));
        expect(box.x, id).toBeGreaterThanOrEqual(0);
        expect(box.x + box.width, id).toBeLessThanOrEqual(width + 1);
      }
    }
  });
});
