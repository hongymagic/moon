import AxeBuilder from "@axe-core/playwright";
import { expect, test } from "@playwright/test";

test("the update guide opens on Moon, with its own metadata and a way back", async ({
  page,
  request,
}) => {
  await page.goto("/#updates");
  await page.getByRole("link", { name: "How updates work" }).click();
  await expect(page).toHaveURL(/\/updates$/);
  await expect(page.getByRole("heading", { level: 1 })).toBeInViewport();
  await expect(page).toHaveTitle("How automatic updates work | Moon");
  await expect(page.locator("link[rel=canonical]")).toHaveAttribute(
    "href",
    "https://moon.hongy.dev/updates",
  );
  await expect(page.locator('meta[property="og:image"]')).toHaveAttribute(
    "content",
    "https://moon.hongy.dev/share-updates.jpg",
  );
  const image = await request.get("/share-updates.jpg");
  expect(image.headers()["content-type"]).toContain("image/jpeg");
  await expect(page.getByRole("link", { name: "Download", exact: true })).toHaveAttribute(
    "href",
    "/#download",
  );
  await page.getByRole("link", { name: "Back to Moon" }).click();
  await expect(page.locator("#updates h2")).toBeInViewport();
});

test("a simulated handoff keeps the chosen workspace, focus and window frames", async ({
  page,
}) => {
  await page.clock.install();
  await page.goto("/updates");
  const desktop = page.getByRole("group", { name: "Demo desktop" });
  const steps = page.getByRole("group", { name: "Update steps" });
  const current = steps.locator('[aria-current="step"]');
  const button = (name: string) => page.getByRole("button", { name, exact: true });
  await button("Play demo").click();
  await expect(current).toHaveText(/Check/);
  await page.clock.fastForward(3000);
  await button("Pause").click();
  await page.clock.fastForward(9000);
  await expect(current).toHaveText(/Check/);
  await button("2 Code").click();
  const terminal = button("Focus Terminal");
  const original = await terminal.boundingBox();
  await button("Swap windows").click();
  await terminal.click();
  await expect(desktop.getByRole("status")).toContainText(
    "Terminal on the left. Terminal has focus.",
  );
  const moved = await terminal.boundingBox();
  expect(moved!.x).toBeLessThan(original!.x);

  await button("Resume").click();
  await page.clock.fastForward(3200);
  await expect(current).toHaveText(/Verify/);
  for (const label of ["Wait", "Hand off", "Ready"]) {
    await page.clock.fastForward(6100);
    await expect(current).toHaveText(new RegExp(label));
    expect(await terminal.boundingBox()).toEqual(moved);
  }
  await expect(button("2 Code")).toHaveAttribute("aria-pressed", "true");
  await expect(terminal).toHaveAttribute("aria-pressed", "true");
  await expect(page.getByText("New version running", { exact: true })).toBeVisible();
  await button("Replay").click();
  await expect(current).toHaveText(/Check/);
  await button("Hand off").click();
  await expect(button("Resume")).toBeVisible();
  await button("Next step").click();
  await expect(current).toHaveText(/Ready/);
  await button("Start over").click();
  await expect(current).toHaveCount(0);
  await expect(button("Play demo")).toBeVisible();
  expect(await terminal.boundingBox()).toEqual(moved);
});

test("leaving the demo pauses it and each interruption explains its outcome", async ({ page }) => {
  await page.goto("/updates");
  await page.getByRole("button", { name: "Play demo" }).click();
  await page.getByRole("link", { name: "Recovery" }).click();
  await expect(page.getByRole("button", { name: "Resume" })).toBeVisible();
  const scenarios = page.getByRole("group", { name: "Update scenarios" });
  for (const [question, answer] of [
    ["I’m offline", "Moon tries again later."],
    ["The download fails a check", "Moon rejects the download."],
    ["The new version won’t start", "The old Moon steps back in."],
    ["I’m playing a game", "Moon waits."],
  ]) {
    const choice = scenarios.getByRole("button", { name: question });
    await choice.press("Enter");
    await expect(choice).toHaveAttribute("aria-pressed", "true");
    await expect(page.locator("#recovery").getByRole("status")).toContainText(answer);
    await expect(page.getByRole("heading", { name: answer })).toBeVisible();
  }
  await page.getByText("How can I check my running version?").click();
  await expect(page.getByText("moon query stats")).toBeVisible();
  await expect(page.getByRole("link", { name: "Inspect update status" })).toHaveAttribute(
    "href",
    /automatic-updates\.md#inspect-a-client$/,
  );
});

test("all five steps and the recovery guidance can be read without scripting", async ({
  browser,
}) => {
  const context = await browser.newContext({ javaScriptEnabled: false });
  const page = await context.newPage();
  await page.goto("/updates");
  await expect(page.locator("#walkthrough li")).toHaveCount(5);
  const verification = page.locator("#walkthrough li").nth(1);
  await expect(verification).toBeVisible();
  await expect(verification).toContainText("Moon checks the release signature");
  await expect(page.getByRole("button", { name: "Play demo" })).toHaveCount(0);
  await expect(page.locator("#recovery article:visible")).toHaveCount(4);
  await page.getByText("How often does Moon check?").click();
  await expect(page.getByText(/then every 30 minutes/)).toBeVisible();
  await expect(page.getByText(/Windows runs a local task/)).toBeVisible();
  await expect(page.getByRole("link", { name: "Read the technical guide" })).toBeVisible();
  await context.close();
});

for (const width of [390, 1366]) {
  test("the update demo fits and stays accessible at " + width + "px", async ({ page }) => {
    await page.setViewportSize({ width, height: 844 });
    await page.goto("/updates");
    await page.getByRole("button", { name: "Wait", exact: true }).click();
    await expect(page.getByText("Waiting for a quiet moment", { exact: true })).toBeVisible();
    const report = await new AxeBuilder({ page }).analyze();
    expect(
      report.violations.map(({ id, nodes }) => [id, nodes.map(({ target }) => target)]),
    ).toEqual([]);
    for (const size of [width, 320, 768, 865]) {
      await page.setViewportSize({ width: size, height: 780 });
      expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBe(size);
    }
  });
}

test("touch controls work with the mobile menu and reduced motion", async ({ browser }) => {
  const context = await browser.newContext({
    viewport: { width: 390, height: 844 },
    hasTouch: true,
    reducedMotion: "reduce",
  });
  const page = await context.newPage();
  await page.goto("/updates");
  await page.getByRole("button", { name: "Verify", exact: true }).tap();
  await expect(page.locator('#walkthrough svg[viewBox="0 0 600 100"] path').last()).toHaveCSS(
    "transition-duration",
    "0s",
  );
  await page.getByRole("button", { name: "2 Code" }).tap();
  await page.getByRole("button", { name: "Swap windows" }).tap();
  await page.getByRole("button", { name: "Open navigation" }).tap();
  await page
    .getByRole("navigation", { name: "Mobile" })
    .getByRole("link", { name: "Questions" })
    .tap();
  await expect(page.locator("#questions-title")).toBeInViewport();
  await page.getByRole("link", { name: "Download", exact: true }).tap();
  await expect(page.getByRole("link", { name: "Download Arm64" })).toBeInViewport();
  await context.close();
});
