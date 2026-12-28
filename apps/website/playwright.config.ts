import { defineConfig } from "@playwright/test";

const baseURL = "http://127.0.0.1:3471";

export default defineConfig({
  testDir: "./e2e",
  testMatch: "**/*.pw.ts",
  fullyParallel: true,
  forbidOnly: Boolean(process.env.CI),
  workers: 2,
  outputDir: "../../target/website-browser-tests",
  reporter: "list",
  use: {
    baseURL,
    viewport: { width: 1366, height: 860 },
    reducedMotion: "reduce",
    trace: "retain-on-failure",
  },
  webServer: {
    command: "bun run start --hostname 127.0.0.1 --port 3471",
    wait: { stdout: /Ready in/ },
    timeout: 30_000,
  },
});
