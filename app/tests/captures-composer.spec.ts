// Captures des écrans qui composent une requête, dans sorties/ecrans/. Pas une vérification :
// `npx playwright test --project=captures captures-composer`.

import { type Page, test } from '@playwright/test'

const DIR = 'sorties/ecrans'

async function open(page: Page, query = '') {
  await page.goto(`/?${query}`)
  await page.getByRole('contentinfo').waitFor()
  await page.locator('.real').first().waitFor()
  await page.waitForTimeout(400)
}
const tab = (page: Page, name: string) => page.getByRole('tablist', { name: 'Requête', exact: true }).getByRole('tab', { name }).click()
const parentTab = (page: Page, name: string) => page.getByRole('tablist', { name: 'Réglages transmis' }).getByRole('tab', { name }).click()
const openTab = (page: Page, name: string) => page.getByRole('tablist', { name: 'Requêtes ouvertes' }).getByRole('tab', { name }).click()
const row = (page: Page, name: string) => page.getByRole('treeitem', { name }).first()
async function pick(page: Page, menu: RegExp, name: string) {
  await page.getByRole('button', { name: menu }).click()
  await page.getByRole('menuitemradio', { name, exact: true }).click()
}
async function editCollection(page: Page) {
  await page.keyboard.press('Control+k')
  await page.keyboard.type('modifier la collection boutique')
  await page.keyboard.press('Enter')
  await page.getByRole('tablist', { name: 'Réglages transmis' }).waitFor()
}

/** Chaque écran dans les deux thèmes, et dans une fenêtre plus petite. */
const VIEWS = [
  { suffix: '', theme: 'dark', width: 1440, height: 900 },
  { suffix: '-clair', theme: 'light', width: 1440, height: 900 },
  { suffix: '-1100', theme: 'dark', width: 1100, height: 700 },
] as const

const SCREENS: Record<string, { query?: string; prepare: (page: Page) => Promise<unknown> }> = {
  'corps-multipart': { query: 'scenario=files', prepare: async () => {} },
  'corps-multipart-vide': { prepare: (page) => pick(page, /^Type de corps/, 'Formulaire multipart') },
  'corps-multipart-refus': {
    query: 'scenario=files',
    prepare: async (page) => {
      await page.getByLabel('Fichier 1 de photo', { exact: true }).fill('/home/moi/Images/enseigne.png')
      await page.getByRole('button', { name: 'Autoriser ce fichier' }).waitFor()
    },
  },
  'corps-multipart-donnees': {
    query: 'scenario=files',
    prepare: async (page) => {
      await page.getByLabel('Fichier 1 de photo', { exact: true }).fill('/home/moi/.local/share/iamapi/coffre.bin')
      await page.getByText('Aucun accord').waitFor()
    },
  },
  'corps-multipart-types': { query: 'scenario=files', prepare: (page) => page.getByRole('button', { name: 'Type de contenu de chaque champ' }).click() },
  'corps-multipart-descriptions': { query: 'scenario=files', prepare: (page) => page.getByRole('button', { name: 'Décrire les lignes' }).click() },
  'corps-multipart-a-choisir': {
    query: 'scenario=files',
    prepare: async (page) => {
      await page.getByRole('button', { name: 'Ajouter un champ' }).click()
      await page.keyboard.type('pièce_jointe_du_dossier_client')
      await page.getByRole('button', { name: 'pièce_jointe_du_dossier_client : champ fichier' }).click()
    },
  },
  'corps-binaire': { query: 'scenario=files', prepare: (page) => openTab(page, 'Rembourser') },
  'corps-binaire-vide': { prepare: (page) => pick(page, /^Type de corps/, 'Fichier binaire') },
  'corps-binaire-absent': {
    query: 'scenario=files',
    prepare: async (page) => {
      await openTab(page, 'Rembourser')
      await page.getByLabel('Chemin du fichier, ligne 1', { exact: true }).fill('pieces/devis-119.pdf')
      await page.getByText('introuvable').first().waitFor()
      await page.keyboard.press('Control+Enter')
      await page.getByRole('heading', { name: 'introuvable' }).waitFor()
    },
  },
  'corps-fichier-change': {
    query: 'scenario=files',
    prepare: async (page) => {
      await openTab(page, 'Rembourser')
      await page.waitForTimeout(300)
      await page.evaluate(() => {
        dispatchEvent(new CustomEvent('fake-disk', { detail: { path: '/home/moi/projets/boutique/pieces/devis-118.pdf', size: 61_400 } }))
        dispatchEvent(new Event('focus'))
      })
      await page.getByText('Changé').waitFor()
    },
  },
  'oauth-client': {
    query: 'scenario=oauth',
    prepare: async (page) => {
      await editCollection(page)
      await parentTab(page, 'Authentification')
    },
  },
  'oauth-herite': {
    query: 'scenario=oauth',
    prepare: async (page) => {
      await tab(page, 'Authentification')
      await page.getByRole('button', { name: 'Obtenir un jeton' }).click()
      await page.getByText('Valable').waitFor()
    },
  },
  'oauth-code': {
    query: 'scenario=oauth',
    prepare: async (page) => {
      await openTab(page, 'Rembourser')
      await tab(page, 'Authentification')
    },
  },
  'oauth-navigateur': {
    query: 'scenario=oauth&browser=never',
    prepare: async (page) => {
      await openTab(page, 'Rembourser')
      await tab(page, 'Authentification')
      await page.getByRole('button', { name: 'Obtenir un jeton' }).click()
      await page.getByText('Donnez votre accord', { exact: false }).first().waitFor()
    },
  },
  'oauth-envoi': {
    query: 'scenario=oauth&browser=never',
    prepare: async (page) => {
      await openTab(page, 'Rembourser')
      await page.keyboard.press('Control+Enter')
      await page.getByText('Donnez votre accord', { exact: false }).first().waitFor()
    },
  },
  'oauth-sans-pkce': {
    query: 'scenario=oauth',
    prepare: async (page) => {
      await row(page, 'Supprimer un client').dblclick()
      await tab(page, 'Authentification')
      await page.getByText('Coupé par ce fichier').scrollIntoViewIfNeeded()
    },
  },
  'oauth-erreur': {
    query: 'scenario=oauth',
    prepare: async (page) => {
      await openTab(page, 'Rembourser')
      await tab(page, 'Authentification')
      await page.getByLabel('Adresse de retour').fill('https://oauth.example/callback')
      await page.getByRole('button', { name: 'Obtenir un jeton' }).click()
      await page.getByRole('alert').waitFor()
    },
  },
  'oauth-champ-vide': {
    prepare: async (page) => {
      await tab(page, 'Authentification')
      await pick(page, /^Type/, 'OAuth 2.0')
      await pick(page, /^Parcours/, 'Code d’autorisation')
      await page.getByLabel('Adresse d’autorisation').fill('https://sso.example/autoriser')
      await page.getByLabel('Adresse du jeton').fill('https://sso.example/jeton')
      await page.getByRole('button', { name: 'Obtenir un jeton' }).click()
      await page.getByRole('alert').first().waitFor()
    },
  },
  'proxy-long': { query: 'proxy=proxy.entreprise.example.sous-domaine-tres-long.sous-domaine-tres-long.mechant.example:3128', prepare: async () => {} },
  'oauth-refus': {
    query: 'scenario=oauth&oauth=oauth.refused',
    prepare: async (page) => {
      await openTab(page, 'Rembourser')
      await tab(page, 'Authentification')
      await page.keyboard.press('Control+Enter')
      await page.getByRole('heading', { name: 'refusé' }).waitFor()
    },
  },
  'authentification-refusee': {
    query: 'scenario=oauth',
    prepare: async (page) => {
      await row(page, 'Lister les factures').dblclick()
      await tab(page, 'Authentification')
      await page.keyboard.press('Control+Enter')
      await page.getByRole('heading', { name: 'hawk' }).waitFor()
    },
  },
  'reglages': { query: 'scenario=inherited', prepare: (page) => tab(page, 'Réglages') },
  'reglages-propres': {
    query: 'scenario=inherited',
    prepare: async (page) => {
      await tab(page, 'Réglages')
      await page.getByLabel('Délai maximal').fill('1500')
      await page.getByRole('checkbox', { name: 'Envoyer User-Agent' }).uncheck()
      await page.getByRole('button', { name: 'Non contrôlé' }).click()
      await page.getByText('se faire passer').scrollIntoViewIfNeeded()
    },
  },
  'reglages-collection': {
    query: 'scenario=files',
    prepare: async (page) => {
      await page.getByLabel('Fichier 1 de photo', { exact: true }).fill('/home/moi/Images/enseigne.png')
      await page.getByRole('button', { name: 'Autoriser ce fichier' }).click()
      await page.getByRole('button', { name: 'Autoriser ce fichier' }).waitFor({ state: 'detached' })
      await editCollection(page)
      await parentTab(page, 'Réglages')
      await page.getByText('/home/moi/Images/enseigne.png').scrollIntoViewIfNeeded()
    },
  },
  'proxy-a-accepter': { query: 'proxy=proxy.interne.example:3128', prepare: (page) => page.getByRole('button', { name: 'Accepter ce proxy' }).waitFor() },
  'proxy-refuse': {
    query: 'proxy=proxy.interne.example:3128',
    prepare: async (page) => {
      await page.keyboard.press('Control+Enter')
      await page.getByRole('heading', { name: 'proxy' }).waitFor()
    },
  },
  'proxy-accepte': {
    query: 'proxy=proxy.interne.example:3128',
    prepare: async (page) => {
      await page.getByRole('button', { name: 'Accepter ce proxy' }).click()
      await page.getByText('Passe par le proxy').waitFor()
    },
  },
  'proxy-masque': { query: 'proxy={{jeton}}:3128', prepare: (page) => page.getByText('à écrire en clair').waitFor() },
  'completion-adresse': {
    query: 'scenario=inherited',
    prepare: async (page) => {
      const address = page.locator('[data-zone=address] input')
      await address.fill('https://api.example/')
      await address.focus()
      await page.keyboard.press('End')
      await page.keyboard.type('{{')
      await page.getByRole('listbox', { name: 'Suggestions' }).waitFor()
    },
  },
  'completion-editeur': {
    query: 'scenario=variables',
    prepare: async (page) => {
      await page.locator('[data-zone=request] .cm-line', { hasText: '"courriel"' }).click()
      await page.keyboard.press('End')
      await page.keyboard.type(' "{{serv')
    },
  },
  'completion-en-tete': {
    prepare: async (page) => {
      await tab(page, 'En-têtes')
      await page.getByRole('button', { name: 'Ajouter un en-tête' }).click()
      await page.keyboard.type('X-')
      await page.keyboard.press('ArrowDown')
    },
  },
  'completion-secret': {
    prepare: async (page) => {
      await tab(page, 'Authentification')
      await pick(page, /^Type/, 'Jeton Bearer')
      await page.getByLabel('Jeton', { exact: true }).focus()
      await page.keyboard.type('{{')
    },
  },
  'bulle-variable': { prepare: (page) => page.locator('[data-zone=address] input').hover({ position: { x: 30, y: 15 } }) },
  'bulle-selection': { prepare: (page) => page.locator('[data-zone=request] .cm-line', { hasText: 'Atelier' }).getByText('Tilleuls').dblclick() },
  'variable-modifier': {
    prepare: async (page) => {
      await page.locator('[data-zone=address] input').hover({ position: { x: 30, y: 15 } })
      await page.getByRole('button', { name: 'Modifier la valeur' }).click()
      await page.locator('dialog[open]').waitFor()
    },
  },
  'variable-extraire': {
    prepare: async (page) => {
      await page.locator('[data-zone=request] .cm-line', { hasText: 'Atelier' }).getByText('Tilleuls').dblclick()
      await page.keyboard.press('F2')
      await page.keyboard.type('host')
      await page.keyboard.press('Enter')
      await page.getByRole('alert').waitFor()
    },
  },
  'certificat': {
    query: 'scenario=certificate',
    prepare: async (page) => {
      await page.keyboard.press('Control+Enter')
      await page.getByRole('heading', { name: 'a expiré' }).waitFor()
    },
  },
}

for (const { suffix, theme, width, height } of VIEWS)
  for (const [name, { query = '', prepare }] of Object.entries(SCREENS))
    test(`${name}${suffix}`, async ({ page }) => {
      await page.setViewportSize({ width, height })
      await open(page, `${query}&theme=${theme}`)
      await prepare(page)
      await page.waitForTimeout(400)
      await page.screenshot({ path: `${DIR}/${name}${suffix}.png` })
    })
