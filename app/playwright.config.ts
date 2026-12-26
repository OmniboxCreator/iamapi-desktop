import { defineConfig } from '@playwright/test'

// Un port tiré du numéro de processus : d'autres copies de travail se testent sur la même machine.
const port = Number((process.env.IAMAPI_TEST_PORT ??= String(20_000 + (process.pid % 20_000))))

export default defineConfig({
  testDir: 'tests',
  outputDir: 'sorties/playwright',
  fullyParallel: true,
  workers: 4,
  forbidOnly: true,
  reporter: [['list']],
  timeout: 20_000,
  expect: { timeout: 5_000 },
  webServer: { command: `node tests/server.mjs ${port}`, url: `http://127.0.0.1:${port}/`, reuseExistingServer: false },
  use: {
    baseURL: `http://127.0.0.1:${port}/`,
    // Celui de la machine : rien à télécharger. IAMAPI_CHROME : là où il n'est pas installé pour tous.
    ...(process.env.IAMAPI_CHROME ? { launchOptions: { executablePath: process.env.IAMAPI_CHROME } } : { channel: 'chrome' }),
    viewport: { width: 1440, height: 900 },
    locale: 'fr-FR',
    timezoneId: 'Europe/Paris',
    permissions: ['clipboard-read', 'clipboard-write'],
  },
  projects: [
    { name: 'parcours', testIgnore: /captures|mesures/ },
    { name: 'mesures', testMatch: /mesures/, dependencies: ['parcours'], fullyParallel: false },
    { name: 'captures', testMatch: /captures/ },
  ],
})
