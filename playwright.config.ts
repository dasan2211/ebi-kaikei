import { defineConfig } from "@playwright/test";

const widths = [960, 1100, 1101, 1280, 1440];
const baseURL = "http://localhost:1420";

export default defineConfig({
  testDir: "./tests/layout",
  outputDir: "./test-results/layout",
  fullyParallel: true,
  workers: 2,
  retries: 0,
  timeout: 30_000,
  reporter: [["dot"], ["json", { outputFile: "test-results/layout-report.json" }]],
  use: {
    baseURL,
    browserName: "chromium",
    headless: true,
    contextOptions: { reducedMotion: "reduce" },
    screenshot: "only-on-failure",
    launchOptions: {
      executablePath: process.env.PLAYWRIGHT_CHROMIUM_EXECUTABLE_PATH || undefined
    }
  },
  projects: [
    { name: "detector", testMatch: "geometry.spec.ts" },
    ...(["ja", "en"] as const).flatMap((locale) => widths.map((width) => ({
      name: `${locale}-${width}`,
      testMatch: "screens.spec.ts",
      metadata: { locale },
      use: { viewport: { width, height: width === 960 ? 680 : 820 } }
    })))
  ],
  webServer: {
    command: "bun run dev",
    url: baseURL,
    reuseExistingServer: true,
    timeout: 30_000
  }
});
