import { defineConfig } from '@playwright/test'

const baseURL = 'http://127.0.0.1:18301'
export default defineConfig({
  testDir: './tests',
  outputDir: '../artifacts/web-playwright',
  timeout: 35000,
  reporter: 'list',
  use: {
    baseURL, viewport: { width: 1440, height: 940 },
    channel: process.env.PW_CHANNEL || (process.platform === 'win32' ? 'msedge' : undefined),
    screenshot: 'only-on-failure',
    serviceWorkers: 'block',
  },
  webServer: {
    command: 'pnpm run preview --host 127.0.0.1 --port 18301 --strictPort',
    url: baseURL,
    reuseExistingServer: false,
  },
})
