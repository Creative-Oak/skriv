// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

import { defineConfig, devices, type Project } from '@playwright/test'
import type { Options } from './e2e/fixtures'

// A port of its own, so the tests never meet a dev server running on 5190.
const PORT = Number(process.env.SKRIV_E2E_PORT ?? 5191)
const production = process.env.SKRIV_DIST === '1'

// Specs that depend on the EditContext vs hidden-textarea input surface (`?input=textarea`).
// Chrome, dialog, storage, responsive, picture, print, and DOCX specs run on `chromium` + `webkit`
// without duplicating Chromium DOM/axe/WASM runs under `chromium-textarea`.
const INPUT_SURFACE_SPECS = [
  'a11y.spec.ts',
  'app.spec.ts',
  'clicks.spec.ts',
  'clipboard.spec.ts',
  'collab.spec.ts',
  'find.spec.ts',
  'formatting.spec.ts',
  'language.spec.ts',
  'lists.spec.ts',
  'paragraph.spec.ts',
  'proofing.spec.ts',
  'textbox.spec.ts',
]

const BROWSERS: Project<Options>[] = [
  // Chrome and Edge: text comes in through EditContext.
  { name: 'chromium', use: { ...devices['Desktop Chrome'], input: 'default' } },
  // The hidden-textarea input path, in Chromium (`?input=textarea`).
  {
    name: 'chromium-textarea',
    testMatch: INPUT_SURFACE_SPECS,
    use: { ...devices['Desktop Chrome'], input: 'textarea' },
  },
  // Safari has no EditContext: the hidden textarea.
  { name: 'webkit', use: { ...devices['Desktop Safari'], input: 'default' } },
]

// Tests tagged `@timing` hold the app to a time budget. Beside four other
// workers the same edit takes up to 70 % longer (replace 500 on letter-100:
// 86–98 ms alone, up to ~170 ms in the parallel suite), so they run after
// everything else, one at a time: `<browser>-timing`, each after the last.
// (A failure in the main projects skips them; `--no-deps` runs them alone.)
const TIMING = /@timing/
const timing = BROWSERS.map(
  (p, i): Project<Options> => ({
    ...p,
    name: `${p.name}-timing`,
    grep: TIMING,
    workers: 1,
    dependencies:
      i === 0 ? BROWSERS.map((b) => b.name as string) : [`${BROWSERS[i - 1]?.name}-timing`],
  }),
)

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
  projects: production
    ? BROWSERS.filter((browser) => browser.name !== 'chromium-textarea').map((browser) => ({
        ...browser,
        grep: /@production/,
      }))
    : [...BROWSERS.map((p) => ({ ...p, grepInvert: TIMING })), ...timing],
  webServer: {
    command: production
      ? `vite preview --port ${PORT} --strictPort`
      : `node scripts/assets.mjs && vite --port ${PORT} --strictPort`,
    url: `http://localhost:${PORT}`,
    reuseExistingServer: false,
    timeout: 120_000,
  },
})
