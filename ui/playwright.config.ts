import { defineConfig } from "@playwright/test";

export default defineConfig({
  testDir: "tests",
  fullyParallel: true,
  timeout: 15_000,
  expect: { timeout: 5_000 },
  use: { actionTimeout: 4_000, trace: "retain-on-failure" },
});
