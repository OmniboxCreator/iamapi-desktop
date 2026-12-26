// Captures des écrans qui rangent une collection, dans sorties/ecrans/. Pas une vérification :
// `npx playwright test --project=captures captures-organiser`.

import { type Page, test } from '@playwright/test'

const DIR = 'sorties/ecrans'

async function open(page: Page, query = '') {
  await page.goto(`/?${query}`)
  await page.getByRole('contentinfo').waitFor()
  await page.getByRole('treeitem').first().waitFor()
  if (!query.includes('unreachable')) await page.locator('.cm-content').first().waitFor()
}
const palette = async (page: Page, text: string) => {
  await page.keyboard.press('Control+k')
  await page.keyboard.type(text)
  await page.keyboard.press('Enter')
}
const tab = (page: Page, name: string) => page.getByRole('tablist', { name: 'Réglages transmis' }).getByRole('tab', { name })

/** Chaque écran dans les deux thèmes, et dans une fenêtre plus petite. */
const VIEWS = [
  { suffix: '', theme: 'dark', width: 1440, height: 900 },
  { suffix: '-clair', theme: 'light', width: 1440, height: 900 },
  { suffix: '-1100', theme: 'dark', width: 1100, height: 700 },
] as const

const SCREENS: Record<string, { query?: string; prepare: (page: Page) => Promise<unknown> }> = {
  'environnement': {
    query: 'scenario=inherited',
    prepare: async (page) => {
      await palette(page, 'modifier environnement recette')
      await page.getByRole('table', { name: 'Variables héritées' }).waitFor()
    },
  },
  'environnement-descriptions': {
    query: 'scenario=inherited',
    prepare: async (page) => {
      await palette(page, 'modifier environnement recette')
      await page.getByRole('button', { name: 'Décrire les lignes' }).click()
    },
  },
  'environnement-sans-parent': {
    query: 'scenario=inherited',
    prepare: async (page) => {
      await palette(page, 'modifier environnement local')
      await page.getByLabel('Autre').fill('rouge')
    },
  },
  'environnement-secret-renomme': {
    query: 'scenario=inherited',
    prepare: async (page) => {
      await palette(page, 'modifier environnement recette')
      await page.getByLabel('Nom, ligne 2').fill('jeton_api')
      await page.getByText('Sa valeur est au coffre').waitFor()
    },
  },
  'environnement-homonyme': {
    prepare: async (page) => {
      await page.keyboard.press('Control+e')
      await page.getByRole('menuitem', { name: 'Nouvel environnement' }).click()
      await page.keyboard.type('Recette')
      await page.keyboard.press('Enter')
      await page.getByRole('alert').waitFor()
    },
  },
  'environnement-renommer-refuse': {
    prepare: async (page) => {
      await palette(page, 'modifier environnement local')
      await page.getByRole('button', { name: 'Renommer « Local »' }).click()
      await page.keyboard.type('recette')
      await page.keyboard.press('Enter')
      await page.getByRole('alert').waitFor()
    },
  },
  'environnement-secret-variantes': {
    query: 'scenario=inherited',
    prepare: async (page) => {
      await palette(page, 'modifier environnement recette')
      await page.getByRole('button', { name: /^region : valeur secrète/ }).click()
      await page.locator('dialog[open]').waitFor()
    },
  },
  'valeur-abandonnee': {
    query: 'scenario=inherited',
    prepare: async (page) => {
      await palette(page, 'modifier environnement recette')
      await page.getByRole('row', { name: 'jeton' }).getByRole('button', { name: 'Remplacer la valeur' }).click()
      await page.keyboard.type('nouveau-secret')
      await page.getByRole('button', { name: 'Retirer jeton' }).click()
      await page.keyboard.press('Control+s')
      await page.locator('footer .message.bad').waitFor()
    },
  },
  'environnement-fautif': {
    query: 'scenario=faulty',
    prepare: async (page) => {
      await palette(page, 'modifier environnement recette')
      await page.getByText('Secours', { exact: true }).waitFor()
      await page.locator('.issue').first().waitFor()
    },
  },
  'environnement-secret': {
    query: 'scenario=inherited',
    prepare: async (page) => {
      await palette(page, 'modifier environnement local')
      await page.getByRole('button', { name: /^host : valeur secrète/ }).click()
      await page.locator('dialog[open]').waitFor()
    },
  },
  'menu-environnements': { query: 'scenario=inherited', prepare: (page) => page.keyboard.press('Control+e') },
  'dossier-en-tetes': {
    query: 'scenario=inherited',
    prepare: async (page) => {
      await page.getByRole('treeitem', { name: 'Clients' }).first().focus()
      await page.keyboard.press('Alt+Enter')
      await page.getByLabel('Nom, ligne 1').waitFor()
    },
  },
  'dossier-reglages': {
    query: 'scenario=inherited',
    prepare: async (page) => {
      await page.getByRole('treeitem', { name: 'Clients' }).first().focus()
      await page.keyboard.press('Alt+Enter')
      await tab(page, 'Réglages').click()
    },
  },
  'dossier-fautif': {
    query: 'scenario=faulty',
    prepare: async (page) => {
      await page.getByRole('treeitem', { name: 'Clients' }).first().focus()
      await page.keyboard.press('Alt+Enter')
      await tab(page, 'En-têtes').click()
    },
  },
  'dossier-fautif-authentification': {
    query: 'scenario=faulty',
    prepare: async (page) => {
      await page.getByRole('treeitem', { name: 'Clients' }).first().focus()
      await page.keyboard.press('Alt+Enter')
      await tab(page, 'Authentification').click()
    },
  },
  'requete-fautive': {
    query: 'scenario=faulty',
    prepare: async (page) => {
      await page.getByRole('treeitem', { name: 'Modifier un client' }).dblclick()
      await page.locator('.issues .issue').first().waitFor()
    },
  },
  'dossier-sans-fichier': {
    prepare: async (page) => {
      await page.getByRole('treeitem', { name: 'Factures' }).first().focus()
      await page.keyboard.press('Alt+Enter')
      await page.getByText('Pas encore de fichier').waitFor()
    },
  },
  'collection-variables': {
    prepare: async (page) => {
      await palette(page, 'modifier la collection boutique')
      await tab(page, 'Variables').click()
    },
  },
  'arbre-glisser': {
    prepare: async (page) => {
      await page.getByRole('treeitem', { name: 'Lister les factures' }).hover()
      await page.mouse.down()
      const box = (await page.getByRole('treeitem', { name: 'Modifier un client' }).boundingBox())!
      await page.mouse.move(box.x + 80, box.y + 40)
      await page.mouse.move(box.x + 80, box.y + 22, { steps: 4 })
    },
  },
  'arbre-glisser-dossier': {
    prepare: async (page) => {
      await page.getByRole('treeitem', { name: 'Lister les factures' }).hover()
      await page.mouse.down()
      const box = (await page.getByRole('treeitem', { name: 'Paiements' }).boundingBox())!
      await page.mouse.move(box.x + 80, box.y - 10)
      await page.mouse.move(box.x + 80, box.y + 13, { steps: 4 })
    },
  },
  'arbre-glisser-refuse': {
    prepare: async (page) => {
      await page.getByRole('treeitem', { name: 'Lister les factures' }).hover()
      await page.mouse.down()
      const box = (await page.getByRole('treeitem', { name: 'Supervision' }).boundingBox())!
      await page.mouse.move(box.x + 80, box.y - 10)
      await page.mouse.move(box.x + 80, box.y + 13, { steps: 4 })
    },
  },
  'arbre-couper-renommer': {
    prepare: async (page) => {
      await page.getByRole('treeitem', { name: 'Lister les factures' }).focus()
      await page.keyboard.press('Control+x')
      await page.getByRole('treeitem', { name: 'Modifier un client' }).focus()
      await page.keyboard.press('F2')
    },
  },
  'arbre-menu': {
    prepare: async (page) => {
      await page.getByRole('treeitem', { name: 'Lister les factures' }).focus()
      await page.keyboard.press('Control+x')
      await page.getByRole('treeitem', { name: 'Clients' }).first().click({ button: 'right' })
    },
  },
  'injoignable': { query: 'scenario=unreachable', prepare: (page) => page.getByRole('heading', { name: 'ne répond pas' }).waitFor() },
  'copie': { query: 'scenario=copied', prepare: (page) => page.getByRole('button', { name: 'Répondre' }).click() },
  'copie-bandeau': { query: 'scenario=copied', prepare: (page) => page.getByRole('tab', { name: 'Variables' }).click() },
  'clone': { query: 'scenario=cloned', prepare: (page) => page.getByRole('button', { name: 'Répondre' }).click() },
  'secrets-a-reprendre': { query: 'scenario=renewed', prepare: (page) => page.getByRole('button', { name: 'Répondre' }).click() },
  'coffre-ouvrir': {
    query: 'vault=locked',
    prepare: async (page) => {
      await page.keyboard.press('Control+Enter')
      await page.getByLabel('Phrase de passe').fill('mauvaise')
      await page.keyboard.press('Enter')
      await page.getByRole('alert').waitFor()
    },
  },
  'coffre-creer': { query: 'vault=none', prepare: (page) => page.getByRole('button', { name: 'Coffre indisponible' }).click() },
  'coffre-panne': { query: 'vault=damaged', prepare: (page) => page.getByRole('button', { name: 'Coffre indisponible' }).click() },
  'trousseau-refuse': { query: 'vault=refused', prepare: (page) => page.keyboard.press('Control+Enter') },
}

for (const { suffix, theme, width, height } of VIEWS)
  for (const [name, { query = '', prepare }] of Object.entries(SCREENS))
    test(`${name}${suffix}`, async ({ page }) => {
      await page.setViewportSize({ width, height })
      await open(page, `${query}&theme=${theme}`)
      await prepare(page)
      await page.waitForTimeout(250)
      await page.screenshot({ path: `${DIR}/${name}${suffix}.png` })
    })
