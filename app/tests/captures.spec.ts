// Captures de référence, dans sorties/captures/. Pas une vérification : `npx playwright test --project=captures`.

import { type Page, test } from '@playwright/test'

const DIR = 'sorties/captures'
const at = new Date('2026-12-23T14:32:07+01:00')

async function open(page: Page, query = '') {
  await page.clock.install({ time: at })
  await page.goto(`/?${query}`)
  await page.clock.resume()
  await page.getByRole('tab', { name: 'Corps' }).first().waitFor()
  await page.locator('.cm-content').first().waitFor()
}
const shoot = (page: Page, name: string) => page.screenshot({ path: `${DIR}/${name}.png` })
const send = (page: Page) => page.keyboard.press('Control+Enter')
const answered = (page: Page, status: string) => page.locator('[data-zone=response] .code', { hasText: status }).waitFor()

async function environment(page: Page, name: string) {
  await page.keyboard.press('Control+e')
  await page.getByRole('menuitemradio', { name }).click()
}
async function openFromTree(page: Page, name: string, folder?: string) {
  if (folder) await page.getByRole('treeitem', { name: folder }).click()
  await page.getByRole('treeitem', { name }).dblclick()
}

/** Même histoire que la maquette : cinq envois, dont un refusé, puis la création réussie. */
async function likeMockup(page: Page, query = '') {
  await open(page, query)
  await openFromTree(page, 'État du service', 'Supervision')
  await environment(page, 'Production')
  await send(page)
  await answered(page, '200')
  await environment(page, 'Recette')
  await page.keyboard.press('Control+w')
  await page.getByRole('treeitem', { name: 'Supervision' }).click()
  await openFromTree(page, 'Lister les factures')
  await environment(page, 'Local')
  await send(page)
  await answered(page, '200')
  await environment(page, 'Recette')
  await page.keyboard.press('Control+w')
  await page.getByRole('tab', { name: 'Lister les clients' }).click()
  await send(page)
  await answered(page, '200')
  await page.getByRole('tab', { name: 'Créer un client' }).click()
  await page.getByRole('tab', { name: 'Corps' }).first().click()
  const line = page.locator('.cm-line', { hasText: '"newsletter"' }).first()
  await line.click()
  await page.keyboard.press('End')
  await page.keyboard.type(' ')
  await send(page)
  await answered(page, '201')
  await page.locator('.cm-gutters .fold').first().waitFor()
  await page.mouse.move(700, 700)
}

test('écran principal, sombre', async ({ page }) => {
  await likeMockup(page)
  await shoot(page, 'sombre')
  await page.getByRole('tab', { name: 'Chronologie' }).click()
  await shoot(page, 'chronologie')
})

test('écran principal, clair', async ({ page }) => {
  await likeMockup(page, 'theme=light')
  await shoot(page, 'clair')
})

test('production, puis confirmation avant d’écrire', async ({ page }) => {
  await likeMockup(page)
  await environment(page, 'Production')
  await page.locator('[data-zone=response] .origin').waitFor()
  await page.mouse.move(700, 700)
  await page.getByRole('tooltip').waitFor({ state: 'detached' })
  await shoot(page, 'production')
  await send(page)
  await page.locator('dialog[open]').waitFor()
  await shoot(page, 'confirmation-production')
})

test('première ouverture', async ({ page }) => {
  await page.goto('/?scenario=first')
  await page.locator('.preview', { hasText: 'user-agent' }).waitFor()
  await shoot(page, 'accueil')
  await page.keyboard.type('localhost:8080/sante?detail=oui')
  await page.locator('.preview .host').waitFor()
  await shoot(page, 'accueil-saisie')
})

test('sans réponse, réponse en bas, volet en-têtes', async ({ page }) => {
  await open(page)
  await shoot(page, 'sans-reponse')
  await page.getByRole('tab', { name: 'En-têtes' }).first().click()
  await send(page)
  await answered(page, '201')
  await page.keyboard.press('Control+j')
  await shoot(page, 'reponse-en-bas')
})

test('en attente', async ({ page }) => {
  await open(page, 'scenario=slow')
  await send(page)
  await page.getByRole('heading', { name: 'En attente de' }).waitFor()
  await shoot(page, 'attente')
})

for (const [scenario, name, code] of [
  ['certificate', 'erreur-certificat', 'Certificat expiré'],
  ['network', 'erreur-reseau', 'Non envoyée'],
  ['missing', 'variable-manquante', 'Non envoyée'],
] as const) {
  test(name, async ({ page }) => {
    await open(page, `scenario=${scenario}`)
    await send(page)
    await answered(page, code)
    await shoot(page, name)
  })
}

test('conflit avec le disque', async ({ page }) => {
  await open(page, 'scenario=conflict')
  await page.locator('.cm-line', { hasText: '"remise"' }).first().click()
  await page.keyboard.press('End')
  await page.keyboard.type(' ')
  await page.locator('main').getByText('Ce fichier a été modifié ailleurs').waitFor()
  await shoot(page, 'conflit')
  await page.getByRole('button', { name: 'Comparer' }).click()
  await page.locator('.cm-changedLine').first().waitFor()
  await shoot(page, 'conflit-comparaison')
})

test('fichier illisible', async ({ page }) => {
  await open(page, 'scenario=unreadable')
  await page.getByRole('treeitem', { name: 'Exporter les clients' }).dblclick()
  await page.getByRole('heading', { name: 'ne se lit pas' }).waitFor()
  await shoot(page, 'fichier-illisible')
  await page.getByRole('button', { name: 'Ouvrir le texte' }).click()
  await page.locator('.cm-faulty').first().waitFor()
  await shoot(page, 'fichier-illisible-texte')
})

test('authentification, variables, recherche, enregistrement', async ({ page }) => {
  await open(page)
  await page.getByRole('tab', { name: 'Authentification' }).click()
  await page.getByText('Héritée : collection').waitFor()
  await shoot(page, 'authentification')
  await page.getByRole('tab', { name: 'Variables' }).click()
  await shoot(page, 'variables')
  await page.keyboard.press('Control+k')
  await page.keyboard.type('cli')
  await shoot(page, 'rechercher-partout')
  await page.keyboard.press('Escape')
  await page.keyboard.press('Control+n')
  await page.keyboard.type('https://a.example/clients')
  await page.keyboard.press('Control+s')
  await page.locator('dialog[open]').waitFor()
  await shoot(page, 'enregistrer-sous')
})

test('recherche dans le corps, JSON invalide, corbeille, menu d’environnement', async ({ page }) => {
  await open(page)
  await page.locator('.cm-line', { hasText: '"remise"' }).first().click()
  await page.keyboard.press('Control+f')
  await page.keyboard.type('le')
  await page.getByRole('button', { name: 'Remplacer', exact: true }).click()
  await page.keyboard.press('Shift+Tab')
  await shoot(page, 'rechercher-dans-le-corps')
  await page.keyboard.press('Escape')
  await page.locator('.cm-line', { hasText: '"remise"' }).first().click()
  await page.keyboard.press('End')
  await page.keyboard.press('Backspace')
  await page.getByText('virgule attendue').waitFor()
  await shoot(page, 'json-invalide')
  await page.keyboard.press('Control+e')
  await page.getByRole('menu').waitFor()
  await shoot(page, 'menu-environnement')
  await page.keyboard.press('Escape')
  await page.getByRole('treeitem', { name: 'Supprimer un client' }).focus()
  await page.keyboard.press('Delete')
  await page.locator('dialog[open]').waitFor()
  await shoot(page, 'corbeille')
})

test('texte brut, puis en-têtes de la requête', async ({ page }) => {
  await likeMockup(page)
  await page.getByRole('button', { name: 'Texte brut' }).click()
  await page.locator('[data-zone=response] .cm-line').first().waitFor()
  await page.getByRole('tab', { name: 'En-têtes' }).first().click()
  await page.locator('[data-row="1"]').hover()
  await shoot(page, 'texte-brut')
})

test('secret refusé par le coffre, puis fermeture', async ({ page }) => {
  await open(page, 'fail=variableSave:secrets.no_key')
  await page.getByRole('tab', { name: 'Authentification' }).click()
  await page.getByRole('button', { name: /^Type/ }).click()
  await page.getByRole('menuitemradio', { name: 'Jeton Bearer' }).click()
  await page.getByLabel('Jeton', { exact: true }).fill('mon-jeton')
  await send(page)
  await page.locator('footer .message').waitFor()
  await shoot(page, 'secret-refuse')
  await page.keyboard.press('Control+w')
  await page.locator('dialog[open]').waitFor()
  await shoot(page, 'secret-refuse-fermeture')
})

test('fichier mal typé', async ({ page }) => {
  await page.goto('/?scenario=misshapen')
  await page.getByRole('heading', { name: 'ne se lit pas' }).waitFor()
  await shoot(page, 'fichier-mal-type')
})

test('zoom de 200 % : 1440x900 vaut 720x450', async ({ page }) => {
  await page.setViewportSize({ width: 720, height: 450 })
  await open(page)
  await environment(page, 'Production')
  await shoot(page, 'zoom-200')
})

test('grosse réponse, par portions', async ({ page }) => {
  await open(page)
  await openFromTree(page, 'Mesures', 'Supervision')
  await send(page)
  await answered(page, '200')
  await page.locator('[data-zone=response] .cm-line').first().waitFor()
  await page.keyboard.press('Control+f')
  await page.keyboard.type('serre-39')
  await page.getByText('1 sur').waitFor()
  await shoot(page, 'grosse-reponse')
})

for (const theme of ['dark', 'light']) {
  test(`1100x700 ${theme}`, async ({ page }) => {
    await page.setViewportSize({ width: 1100, height: 700 })
    await likeMockup(page, `theme=${theme}`)
    await shoot(page, `1100x700-${theme === 'dark' ? 'sombre' : 'clair'}`)
  })
}
