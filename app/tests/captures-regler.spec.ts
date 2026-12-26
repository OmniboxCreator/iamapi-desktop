// Captures des réglages, des cookies et de l'import, dans sorties/ecrans/. Pas une vérification :
// `npx playwright test --project=captures captures-regler`.

import { type Page, test } from '@playwright/test'

const DIR = 'sorties/ecrans'

async function open(page: Page, query = '') {
  await page.goto(`/?${query}`)
  await page.getByRole('contentinfo').waitFor()
  await page.locator(query.includes('scenario=first') ? '.preview .path, .preview p' : '.real').first().waitFor()
  await page.waitForTimeout(400)
}
const dialog = (page: Page) => page.locator('dialog[open]').last()
const button = (page: Page, name: string | RegExp) => dialog(page).getByRole('button', { name })
async function settings(page: Page, section?: string) {
  await page.keyboard.press('Control+,')
  if (section) await dialog(page).getByRole('tab', { name: section }).click()
}
async function cookies(page: Page) {
  await page.keyboard.press('Control+Shift+C')
  await dialog(page).getByRole('table').or(dialog(page).getByText('Aucun cookie ici')).waitFor()
}
async function importFile(page: Page) {
  await page.keyboard.press('Control+k')
  await page.keyboard.type('importer')
  await page.keyboard.press('Enter')
  await dialog(page).getByRole('listbox').waitFor()
}
async function failed(page: Page) {
  await page.keyboard.press('Control+Enter')
  await page.locator('.advice').waitFor()
}

const VIEWS = [
  { suffix: '', theme: 'dark', width: 1440, height: 900 },
  { suffix: '-clair', theme: 'light', width: 1440, height: 900 },
  { suffix: '-1100', theme: 'dark', width: 1100, height: 700 },
] as const

const SCREENS: Record<string, { query?: string; prepare: (page: Page) => Promise<unknown> }> = {
  'reglages-apparence': { prepare: (page) => settings(page) },
  'reglages-envoi': {
    prepare: async (page) => {
      await settings(page, 'Envoi')
      await button(page, 'Non contrôlés').click()
    },
  },
  'reglages-proxy': { prepare: (page) => settings(page, 'Proxy') },
  'reglages-proxy-manuel': { query: 'manual=proxy.interne.example&password=1', prepare: (page) => settings(page, 'Proxy') },
  'reglages-proxy-script': { query: 'script=http://pac.interne.example/proxy.pac', prepare: (page) => settings(page, 'Proxy') },
  'proxy-par-script': {
    query: 'script=http://pac.interne.example/proxy.pac',
    prepare: async (page) => {
      await page.keyboard.press('Control+Enter')
      await page.getByRole('tab', { name: 'Chronologie' }).click()
    },
  },
  'proxy-script-injoignable': {
    query: 'script=http://pac.interne.example/proxy.pac&skipped=1',
    prepare: async (page) => {
      await page.keyboard.press('Control+Enter')
      await page.getByText('La requête est partie sans lui').first().waitFor()
    },
  },
  'reglages-proxy-refus': {
    prepare: async (page) => {
      await settings(page, 'Envoi')
      await page.getByLabel('Délai maximal').fill('30 s')
      await dialog(page).getByRole('tab', { name: 'Proxy' }).click()
      await button(page, 'Saisi à la main').click()
      await page.getByLabel('Hôte').fill('http://proxy')
      await page.getByLabel('Port', { exact: true }).fill('99999')
      await button(page, 'Enregistrer').click()
      await dialog(page).getByRole('tab', { name: 'Proxy' }).click()
    },
  },
  'reglages-a-propos': { prepare: (page) => settings(page, 'À propos') },
  'cookies': {
    prepare: async (page) => {
      await cookies(page)
      await button(page, 'Afficher la valeur de session').click()
    },
  },
  'cookies-choix': {
    prepare: async (page) => {
      await cookies(page)
      await page.getByLabel('Choisir tous les cookies de .boutique.example').check()
    },
  },
  'cookies-vide': { query: 'jar=0', prepare: cookies },
  'cookies-site': {
    query: 'fail=requestSend:net.cookies_unsent',
    prepare: async (page) => {
      await failed(page)
      await page.getByRole('button', { name: 'Voir ces cookies' }).click()
      await dialog(page).getByRole('table').waitFor()
    },
  },
  'cookies-erreur': { query: 'fail=requestSend:net.cookies_unsent', prepare: failed },
  'cookies-modifier': {
    prepare: async (page) => {
      await cookies(page)
      await button(page, 'Modifier session').click()
    },
  },
  'cookies-ajouter-refus': {
    prepare: async (page) => {
      await cookies(page)
      await button(page, 'Ajouter').click()
      await page.keyboard.type('__Host-essai')
      await page.getByLabel('Secure').uncheck()
      await page.keyboard.press('Enter')
      await dialog(page).getByRole('alert').waitFor()
    },
  },
  'cookies-tout-supprimer': {
    prepare: async (page) => {
      await cookies(page)
      await button(page, 'Tout supprimer').click()
      await page.getByRole('alertdialog').waitFor()
    },
  },
  'proxy-injoignable': { query: 'fail=requestSend:net.proxy_unreachable', prepare: failed },
  'import-accueil': { query: 'scenario=first', prepare: async () => {} },
  'import-plan': { prepare: importFile },
  'import-plan-dossier': {
    prepare: async (page) => {
      await page.getByRole('treeitem', { name: 'Paiements' }).click({ button: 'right' })
      await page.getByRole('menuitem', { name: 'Importer un fichier ici' }).click()
      await dialog(page).getByRole('listbox').waitFor()
    },
  },
  'import-environnement': { query: 'file=environment', prepare: importFile },
  'import-hostile': { query: 'file=hostile', prepare: importFile },
  'import-10000': {
    query: 'file=large',
    prepare: async (page) => {
      await importFile(page)
      await button(page, 'En partie').click()
    },
  },
  'import-fait': {
    prepare: async (page) => {
      await importFile(page)
      await button(page, 'Importer').click()
      await button(page, 'Annuler l’import').waitFor()
    },
  },
  'import-annule-en-partie': {
    prepare: async (page) => {
      await importFile(page)
      await button(page, 'Importer').click()
      await button(page, 'Fermer').click()
      await page.getByRole('treeitem', { name: 'État du service' }).first().dblclick()
      await page.locator('[data-zone=address] input').fill('{{base_url}}/sante')
      await page.keyboard.press('Control+k')
      await page.keyboard.type('dernier import')
      await page.keyboard.press('Enter')
      await button(page, 'Annuler l’import').click()
      await dialog(page).getByText('Modifiés, renommés ou ajoutés depuis').waitFor()
    },
  },
  'curl-non-repris': {
    prepare: async (page) => {
      await page.evaluate(() => navigator.clipboard.writeText("curl -k --proxy proxy:3128 --cert moi.p12 -H 'Authorization: Bearer abc.def' https://api.boutique.example/clients"))
      await page.locator('[data-zone=address] input').focus()
      await page.keyboard.press('Control+a')
      await page.keyboard.press('Control+v')
      await page.getByText('Non repris de la commande curl').first().waitFor()
    },
  },
  'menu-reglages': { prepare: (page) => page.getByRole('button', { name: 'Thème, langue et réglages' }).click() },
  'certificats-non-controles': {
    prepare: async (page) => {
      await settings(page, 'Envoi')
      await button(page, 'Non contrôlés').click()
      await button(page, 'Enregistrer').click()
      await page.getByRole('button', { name: 'Certificat non contrôlé' }).waitFor()
    },
  },
}

for (const [name, { query = '', prepare }] of Object.entries(SCREENS))
  for (const { suffix, theme, width, height } of VIEWS)
    test(`${name}${suffix}`, async ({ page }) => {
      await page.setViewportSize({ width, height })
      await open(page, `${query}&theme=${theme}`)
      await prepare(page)
      await page.mouse.move(2, height - 60)
      await page.waitForTimeout(300)
      await page.screenshot({ path: `${DIR}/${name}${suffix}.png` })
    })
