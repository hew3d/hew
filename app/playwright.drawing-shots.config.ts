import { defineConfig } from '@playwright/test'
import base from './playwright.config'

/**
 * Picture capture for the drawings-in-components renderer
 * (e2e/drawing-shots/). Kept out of the main suite: its files are `*.shots.ts`,
 * which `playwright.config.ts` does not match. Pictures are only comparable
 * between runs on one machine.
 */
export default defineConfig({
  ...base,
  testDir: './e2e/drawing-shots',
  testMatch: '**/*.shots.ts',
  retries: 0,
  timeout: 60_000,
  projects: (base.projects ?? []).filter((p) => p.name === 'chromium'),
})
