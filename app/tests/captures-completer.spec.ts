// Captures des écrans venus après coup : ranger sans collection, accords, OAuth 2.0, réglages d'une collection. Dans
// sorties/ecrans/. Pas une vérification : `npx playwright test --project=captures captures-completer`.

import { type Page, test } from '@playwright/test'

const DIR = 'sorties/ecrans'
const PICK = 'pick=/home/moi/projets/boutique/certs/client.crt'
const VIEWS = [
  { suffix: '', theme: 'dark', width: 1440, height: 900, language: 'fr' },
  { suffix: '-clair', theme: 'light', width: 1440, height: 900, language: 'fr' },
  { suffix: '-1100', theme: 'dark', width: 1100, height: 700, language: 'en' },
  { suffix: '-etroit', theme: 'light', width: 720, height: 900, language: 'fr' },
] as const

const SCREENS: Record<string, { query?: string; prepare: (page: Page) => Promise<unknown> }> = {
  'ranger-sans-collection': {
    query: 'scenario=first',
    prepare: async (page) => {
      await page.keyboard.type('localhost:8080/sante')
      await page.keyboard.press('Enter')
      await page.locator('[data-zone=response] .code').waitFor()
      await page.keyboard.press('Control+s')
    },
  },
  ranger: {
    prepare: async (page) => {
      await page.keyboard.press('Control+n')
      await page.keyboard.type('https://a.example/unique')
      await page.keyboard.press('Control+s')
    },
  },
  accords: {
    query: 'proxy=proxy.interne.example:3128',
    prepare: async (page) => {
      await page.getByRole('button', { name: /Accepter ce proxy|Accept this proxy/ }).click()
      await page.getByRole('main').getByRole('tab', { name: /Réglages|Settings/ }).click()
      await page.getByRole('button', { name: /^(Non contrôlé|Not checked)$/ }).click()
      await collection(page, /Réglages|Settings/)
      const show = page.getByRole('button', { name: /Afficher les autorisations|Show permissions/ })
      await show.click()
      await show.evaluate((element) => element.closest('dd')!.scrollIntoView({ block: 'start' }))
    },
  },
  'oauth-reglages': {
    query: 'scenario=oauth',
    prepare: async (page) => {
      await page.getByRole('banner').getByRole('tab', { name: 'Rembourser' }).click()
      await page.getByRole('main').getByRole('tab', { name: /^Auth/ }).click()
      const group = (name: RegExp) => page.getByRole('group', { name })
      await group(/Jeton à envoyer|Token to send/).getByRole('button', { name: 'id_token' }).click()
      await group(/Renouveler d’office|Renew automatically/).getByRole('button', { name: /Oui|Yes/ }).click()
      for (const [list, name, value] of [[/Ajouté à l’autorisation|Added to the authorization/, 'prompt', 'login'], [/Ajouté à la demande|Added to the token/, 'audience', 'https://api.boutique.example/v2']] as const) {
        await group(list).getByRole('button').last().click()
        await page.keyboard.type(name)
        await page.keyboard.press('Tab')
        await page.keyboard.type(value)
      }
      await group(/Jeton à envoyer|Token to send/).evaluate((element) => element.scrollIntoView({ block: 'start' }))
    },
  },
  verifications: {
    prepare: async (page) => {
      await page.getByRole('main').getByRole('tab', { name: 'Tests' }).click()
      const add = page.getByRole('button', { name: /Ajouter une assertion|Add assertion/ })
      await add.click()
      await add.click()
      await page.locator('.rule select').last().selectOption('isNumber')
    },
  },
  'proxy-collection': {
    query: 'proxy=proxy.interne.example:3128&account=ada',
    prepare: async (page) => {
      await collection(page, /Réglages|Settings/)
      await page.getByLabel(/^(Mot de passe|Password)$/).fill('sentinelle')
      await page.getByRole('group', { name: 'Proxy', exact: true }).evaluate((element) => element.scrollIntoView({ block: 'start' }))
    },
  },
  'proxy-collection-herite': {
    prepare: async (page) => {
      await collection(page, /Réglages|Settings/)
      await page.getByRole('group', { name: 'Proxy', exact: true }).evaluate((element) => element.scrollIntoView({ block: 'center' }))
    },
  },
  'certificats-collection': {
    query: PICK,
    prepare: async (page) => {
      await collection(page, /Réglages|Settings/)
      await certificate(page)
    },
  },
  'certificats-environnement': {
    query: PICK,
    prepare: async (page) => {
      await page.keyboard.press('Control+k')
      await page.keyboard.type('environ recette')
      await page.getByRole('option', { name: /(Modifier l’environnement|Edit environment) Recette/ }).click()
      await page.getByRole('button', { name: /^(Ajouter un certificat client|Add a client certificate)$/ }).waitFor()
      await certificate(page)
    },
  },
  parents: {
    query: 'scenario=inherited',
    prepare: async (page) => {
      await page.keyboard.press('Control+k')
      await page.keyboard.type('environ recette')
      await page.getByRole('option', { name: /(Modifier l’environnement|Edit environment) Recette/ }).click()
      const add = page.getByRole('button', { name: /^(Ajouter un parent|Add a parent)$/ })
      await add.click()
      await page.getByRole('menuitem', { name: 'Production' }).click()
      await add.click()
    },
  },
  types: {
    query: 'scenario=inherited',
    prepare: async (page) => {
      await page.keyboard.press('Control+k')
      await page.keyboard.type('environ recette')
      await page.getByRole('option', { name: /(Modifier l’environnement|Edit environment) Recette/ }).click()
      await page.getByRole('button', { name: /^Type (de|of) port/ }).click()
    },
  },
  reponse: {
    prepare: async (page) => {
      await page.keyboard.press('Control+Enter')
      await page.getByRole('button', { name: /^(Effacer la réponse|Clear the response)$/ }).waitFor()
    },
  },
  'ordre-scripts': { prepare: (page) => collection(page, 'Scripts') },
  'pile-script': {
    query: 'checks',
    prepare: async (page) => {
      await page.getByRole('main').getByRole('tab', { name: 'Tests' }).click()
      await page.getByRole('checkbox', { name: /Exécuter les scripts|Run the scripts/ }).click()
      await page.keyboard.press('Control+Enter')
      await page.getByRole('tab', { name: /^(Résultats|Results)/ }).click()
    },
  },
  extraire: {
    prepare: async (page) => {
      await page.getByRole('main').getByRole('tab', { name: 'Scripts' }).click()
      await page.getByLabel(/Phase du script|Script phase/).selectOption('extract')
      for (const [expression, name] of [['token', 'jeton_recu'], ['rows[0].id', 'premier_client']] as const) {
        await page.getByRole('button', { name: /^(Garder une valeur|Keep a value)$/ }).click()
        await page.keyboard.press('End')
        await page.keyboard.type(expression)
        await page.keyboard.press('Tab')
        await page.keyboard.type(name)
      }
    },
  },
  'accueil-ordinaire': {
    prepare: async (page) => {
      const tabs = page.getByRole('banner').getByRole('tab')
      while (await tabs.count()) {
        await page.keyboard.press('Control+w')
        await page.waitForTimeout(150)
      }
    },
  },
}

/** Un certificat ajouté, à moitié rempli. */
async function certificate(page: Page) {
  const add = page.getByRole('button', { name: /^(Ajouter un certificat client|Add a client certificate)$/ })
  await add.click()
  await page.keyboard.type('*.interne.example:8443')
  await page.getByRole('button', { name: /(Certificat|Certificate)$/ }).first().click()
  await page.locator('fieldset', { has: page.locator('legend', { hasText: 'interne.example' }) }).evaluate((element) => element.scrollIntoView({ block: 'center' }))
}

/** Réglages de la première collection. */
async function collection(page: Page, tab: string | RegExp) {
  await page.getByRole('treeitem').first().focus()
  await page.keyboard.press('Alt+Enter')
  await page.getByRole('main').getByRole('tab', { name: tab }).first().click()
}

for (const [name, { query = '', prepare }] of Object.entries(SCREENS))
  for (const { suffix, theme, width, height, language } of VIEWS)
    test(`${name}${suffix}`, async ({ page }) => {
      await page.setViewportSize({ width, height })
      await page.goto(`/?theme=${theme}&language=${language}&${query}`)
      await page.getByRole('contentinfo').waitFor()
      await page.waitForTimeout(400)
      await prepare(page)
      await page.mouse.move(2, height - 60)
      await page.waitForTimeout(300)
      await page.screenshot({ path: `${DIR}/${name}${suffix}.png` })
    })
