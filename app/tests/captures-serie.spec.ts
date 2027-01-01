// Captures de l'exécution en série, dans sorties/ecrans/. Pas une vérification :
// `npx playwright test --project=captures captures-serie`.

import { expect, type Page, test } from '@playwright/test'

const DIR = 'sorties/ecrans'
type Language = 'fr' | 'en'
const WORDS = {
  fr: { run: 'Exécuter…', trust: /Exécuter les scripts et tests/, options: /^Options/, pick: 'Choisir un fichier…', entries: 'Requêtes de la série', settings: 'Réglages', tags: 'Réglages transmis', back: /^Retour à la liste/, report: 'Rapport…', failures: /^Échecs/ },
  en: { run: 'Run…', trust: /^Run the scripts and tests/, options: /^Options/, pick: 'Choose a file…', entries: 'Requests of the run', settings: 'Settings', tags: 'Passed on settings', back: /^Back to the list/, report: 'Report…', failures: /^Failures/ },
}
type Words = (typeof WORDS)[Language]

/** Ouvre le volet « Exécuter » d'un élément de l'arbre, par son menu. */
async function prepare(page: Page, words: Words, row: string) {
  await page.getByRole('treeitem', { name: row }).first().click({ button: 'right' })
  await page.getByRole('menuitem', { name: words.run }).click()
  await page.locator('#series-start').waitFor()
}
async function play(page: Page, words: Words, row = 'Boutique') {
  await prepare(page, words, row)
  await page.getByRole('button', { name: words.options }).click()
  const trust = page.getByRole('checkbox', { name: words.trust })
  await trust.click()
  await expect(trust).toBeChecked()
  await page.getByRole('button', { name: words.options }).click()
  await page.locator('#series-start').click()
  await page.getByRole('button', { name: words.report }).waitFor({ timeout: 15_000 })
}
const entry = (page: Page, words: Words, name: string) => page.getByRole('listbox', { name: words.entries }).getByRole('option', { name })

const SCREENS: Record<string, { query?: string; prepare: (page: Page, words: Words) => Promise<unknown> }> = {
  volet: { prepare: (page, words) => prepare(page, words, 'Boutique') },
  options: {
    prepare: async (page, words) => {
      await prepare(page, words, 'Boutique')
      await page.getByRole('button', { name: words.options }).click()
      await page.getByRole('button', { name: words.pick }).click()
      await page.getByRole('table').last().waitFor()
    },
  },
  'donnees-larges': {
    query: 'data=wide',
    prepare: async (page, words) => {
      await prepare(page, words, 'Boutique')
      await page.getByRole('button', { name: words.options }).click()
      await page.locator('#series-lanes').fill('50')
      await page.getByRole('button', { name: words.pick }).click()
      await page.getByRole('table').last().scrollIntoViewIfNeeded()
    },
  },
  'en-cours': {
    query: 'speed=0.3',
    prepare: async (page, words) => {
      await prepare(page, words, 'Boutique')
      await page.locator('#series-start').click()
      await page.waitForTimeout(1500)
    },
  },
  bilan: { prepare: play },
  'bilan-donnees': {
    prepare: async (page, words) => {
      await prepare(page, words, 'Clients')
      await page.getByRole('button', { name: words.options }).click()
      await page.getByRole('button', { name: words.pick }).click()
      await page.getByRole('table').last().waitFor()
      await page.getByRole('button', { name: words.options }).click()
      await play(page, words, 'Clients')
    },
  },
  'bilan-refus': { prepare: async (page, words) => (await page.getByRole('treeitem', { name: 'Supervision' }).click(), await play(page, words, 'Supervision')) },
  detail: {
    prepare: async (page, words) => {
      await play(page, words)
      await entry(page, words, 'Rembourser').click()
      await page.getByRole('tabpanel').last().waitFor()
    },
  },
  'detail-sans-reponse': {
    prepare: async (page, words) => {
      await play(page, words)
      await entry(page, words, 'Joindre la banque').click()
    },
  },
  rapport: {
    prepare: async (page, words) => {
      await play(page, words)
      await page.getByRole('button', { name: words.report }).click()
    },
  },
  'de-cote': {
    prepare: async (page, words) => {
      await page.getByRole('treeitem', { name: 'Supervision' }).click()
      await prepare(page, words, 'Tableaux')
      await page.locator('[aria-controls=series-aside]').click()
    },
  },
  vide: { query: 'count=0', prepare: (page, words) => prepare(page, words, 'Boutique') },
  une: { query: 'count=1', prepare: play },
  mille: { query: 'count=1000&speed=100', prepare: play },
  etiquettes: {
    prepare: async (page, words) => {
      await page.getByRole('treeitem', { name: 'Clients' }).first().focus()
      await page.keyboard.press('Alt+Enter')
      await page.getByRole('tablist', { name: words.tags }).getByRole('tab', { name: words.settings }).click()
      await page.locator('#tags').fill('une étiquette vraiment très longue, nuit, facturation,')
    },
  },
}

const VIEWS = [
  { suffix: '', theme: 'dark', width: 1440, height: 900, language: 'fr' },
  { suffix: '-clair', theme: 'light', width: 1440, height: 900, language: 'fr' },
  { suffix: '-1100', theme: 'dark', width: 1100, height: 700, language: 'en' },
  { suffix: '-etroit', theme: 'light', width: 720, height: 900, language: 'fr' },
] as const

for (const [name, { query = '', prepare: act }] of Object.entries(SCREENS))
  for (const { suffix, theme, width, height, language } of VIEWS)
    test(`serie-${name}${suffix}`, async ({ page }) => {
      await page.setViewportSize({ width, height })
      await page.goto(`/?scenario=series&theme=${theme}&language=${language}&${query}`)
      await page.getByRole('contentinfo').waitFor()
      await page.getByRole('treeitem').first().waitFor()
      await act(page, WORDS[language])
      await page.waitForTimeout(250)
      await page.screenshot({ path: `${DIR}/serie-${name}${suffix}.png` })
    })
