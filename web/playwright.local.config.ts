import { defineConfig } from '@playwright/test'

export default defineConfig({
  testDir: './tests',
  testMatch: '**/local.e2e.ts',
  outputDir: '../artifacts/web-local',
  reporter: 'list',
  timeout: 90000,
  use: {
    viewport: { width: 1440, height: 940 },
    channel: process.env.PW_CHANNEL || (process.platform === 'win32' ? 'msedge' : undefined),
    serviceWorkers: 'block',
    screenshot: 'only-on-failure',
  },
})
