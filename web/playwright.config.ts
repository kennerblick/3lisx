import { defineConfig } from "@playwright/test";

export default defineConfig({
  testDir: "tests",
  forbidOnly: true,
  fullyParallel: true,
  reporter: "list",
  use: {
    // The management creates its own certificate.
    ignoreHTTPSErrors: true,
    locale: "en-GB",
    trace: "retain-on-failure",
  },
  projects: [
    { name: "chromium", use: { browserName: "chromium" } },
    { name: "firefox", use: { browserName: "firefox" } },
  ],
});
