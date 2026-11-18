// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

import { defineConfig, devices } from '@playwright/test'
import type { Options } from './e2e/fixtures'

// A port of its own, so the tests never meet a dev server running on 5190.
const PORT = Number(process.env.SKRIV_E2E_PORT ?? 5191)

export default defineConfig<Options>({
  testDir: 'e2e',
  outputDir: 'test-results',
  fullyParallel: true,
  forbidOnly: !!process.env.CI,
  retries: process.env.CI ? 1 : 0,
  reporter: process.env.CI ? [['list'], ['html', { open: 'never' }]] : 'list',
  use: {
    baseURL: `http://localhost:${PORT}`,
    viewport: { width: 1280, height: 900 },
    acceptDownloads: true,
    trace: 'retain-on-failure',
  },
  projects: [
    // Chrome and Edge: text comes in through EditContext.
    { name: 'chromium', use: { ...devices['Desktop Chrome'], input: 'default' } },
    // The hidden-textarea input path, in Chromium (`?input=textarea`).
    { name: 'chromium-textarea', use: { ...devices['Desktop Chrome'], input: 'textarea' } },
    // Safari has no EditContext: the hidden textarea.
    { name: 'webkit', use: { ...devices['Desktop Safari'], input: 'default' } },
  ],
  webServer: {
    command: `node scripts/assets.mjs && vite --port ${PORT} --strictPort`,
    url: `http://localhost:${PORT}`,
    reuseExistingServer: false,
    timeout: 120_000,
  },
})
