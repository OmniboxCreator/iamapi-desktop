// Colonnes et barres dans un volet étroit : une valeur se lit, un bouton s'atteint, ce qui est coupé se voit coupé. Le
// tableau défile plutôt que d'écraser ce qui compte.

import type { Locator, Page } from '@playwright/test'
import { type App, expect, test } from './page'

const width = async (target: Locator) => (await target.boundingBox())!.width
async function editEnvironment(app: App, scenario: string) {
  await app.open(scenario)
  await app.press('Control+k')
  await app.type('modifier environnement recette')
  await app.press('Enter')
  await app.page.getByLabel('Valeur de host').waitFor()
}
/** Un enfant de cette cellule en sort-il, au point d'en couvrir une autre ? */
const overflows = (cell: Locator) =>
  cell.evaluate((element) => {
    const { right } = element.getBoundingClientRect()
    return [...element.querySelectorAll('button, .type')].some((child) => child.getBoundingClientRect().width > 0 && child.getBoundingClientRect().right > right + 1)
  })
const valueCell = (page: Page, name: string) => page.getByRole('row', { name }).locator('[data-cell=value]')

for (const [w, h] of [[1440, 900], [1100, 700], [720, 450], [550, 350]] as const)
  test(`${w}x${h} : le tableau des variables garde sa colonne « Valeur », descriptions affichées ou non`, async ({ app, page }) => {
    await page.setViewportSize({ width: w, height: h })
    await editEnvironment(app, 'scenario=inherited')
    for (const isDescribed of [false, true]) {
      if (isDescribed) await page.getByRole('button', { name: 'Décrire les lignes' }).click()
      expect(await width(valueCell(page, 'port')), `descriptions : ${isDescribed}`).toBeGreaterThanOrEqual(isDescribed ? 190 : 140)
      expect(await width(page.getByLabel('Valeur de port'))).toBeGreaterThan(60)
      for (const name of ['jeton', 'port', 'region']) expect(await overflows(valueCell(page, name)), name).toBe(false)
    }
    const secret = page.getByRole('button', { name: 'region : valeur secrète' })
    await secret.scrollIntoViewIfNeeded()
    expect(await app.isReachable(secret)).toBe(true)
  })

test('1100x700 : dans le volet d’une requête, verrou, croix et origine restent à l’écran', async ({ app, page }) => {
  await page.setViewportSize({ width: 1100, height: 700 })
  await app.open('scenario=copied')
  await app.requestTab('Variables').click()
  // La raison, coupée ici, se lit en entier dans la bulle.
  await page.getByRole('row', { name: 'jeton' }).locator('.value').hover()
  await expect(page.getByRole('tooltip')).toHaveText('en attente de votre réponse')
  await page.getByRole('button', { name: 'Ajouter une variable' }).click()
  await app.type('ma_variable_de_test')
  const scroller = page.locator('#request-panel .scroll')
  expect(await scroller.evaluate((pane) => pane.scrollWidth - pane.clientWidth)).toBeLessThanOrEqual(0)
  for (const name of ['ma_variable_de_test : valeur secrète', 'Retirer ma_variable_de_test']) expect(await app.isReachable(page.getByRole('button', { name })), name).toBe(true)
})

test('1440x900 : une description écrite dans le fichier ne pousse pas la croix de sa ligne hors du volet', async ({ app, page }) => {
  await app.open()
  await app.pull({ http: { headers: [{ name: 'Accept', value: 'application/json', description: 'Ce que le client sait lire' }] }, runtime: { variables: [{ name: 'ville', value: 'Paris', description: 'Du client' }] } })
  for (const [tab, name] of [['En-têtes', 'Accept'], ['Variables', 'ville']] as const) {
    await app.requestTab(tab).click()
    await expect(page.getByLabel(`Description de ${name}`)).not.toHaveValue('')
    const cross = page.getByRole('button', { name: `Retirer ${name}`, exact: true })
    expect(await app.isReachable(cross), tab).toBe(true)
    const [box, frame] = [(await cross.boundingBox())!, (await page.locator('.pane[data-zone=request]').boundingBox())!]
    expect(box.x + box.width).toBeLessThanOrEqual(frame.x + frame.width)
    // Survolée, la ligne prend sa couleur d'un bord à l'autre, gestes collés compris.
    const row = page.getByRole('row', { name })
    await row.first().hover()
    const colors = await row.first().locator('td').evaluateAll((cells) => cells.map((cell) => getComputedStyle(cell).backgroundColor))
    expect(new Set(colors).size, tab).toBe(1)
  }
})

test('1100x700 : la valeur et ses boutons restent à portée, descriptions affichées', async ({ app, page }) => {
  await page.setViewportSize({ width: 1100, height: 700 })
  await app.open()
  await app.pull({ runtime: { variables: [{ name: 'cle', secret: true, description: 'Une par poste' }] } })
  await app.requestTab('Variables').click()
  const own = page.getByRole('table', { name: 'Variables déclarées ici' })
  await expect(own.getByLabel('Description de cle')).toHaveValue('Une par poste')
  expect(await app.isReachable(own.getByRole('button', { name: 'Actions sur cle' }))).toBe(true)
})

test('une valeur coupée se voit coupée, et se lit entière dès qu’on y entre', async ({ app, page }) => {
  await app.open()
  await app.requestTab('En-têtes').click()
  const field = page.getByLabel('Valeur de Accept', { exact: true })
  await field.fill(`application/json; ${'profil=long; '.repeat(20)}fin`)
  await app.press('Tab')
  const text = field.locator('xpath=..').locator('.text')
  await expect(text).toHaveCSS('text-overflow', 'ellipsis')
  expect(await text.evaluate((element) => element.scrollWidth > element.clientWidth)).toBe(true)
  await field.focus()
  await app.press('End')
  await expect(text).not.toHaveCSS('overflow', 'hidden')
})

test.describe('formulaire multipart étroit', () => {
  test('1100 px : le chemin se tape, et le bouton « Choisir » reste à portée, nommé', async ({ app, page }) => {
    await page.setViewportSize({ width: 1100, height: 700 })
    await app.open('scenario=files')
    await page.getByRole('button', { name: 'photo : champ fichier' }).click()
    await page.getByRole('button', { name: 'photo : champ fichier' }).click()
    const field = page.getByLabel('Fichier 1 de photo', { exact: true })
    await expect(field).toHaveValue('')
    expect(await field.evaluate((input) => input.clientWidth)).toBeGreaterThan(90)
    await field.fill('{{dossier}}/photo.jpg')
    await expect(field).toHaveValue('{{dossier}}/photo.jpg')
    await field.fill('')
    await app.press('Tab')
    await expect(page.getByRole('button', { name: /^Choisir un fichier.*photo/ })).toBeFocused()
  })

  for (const w of [880, 960, 1024, 1100, 1180])
    test(`${w} px : la barre du corps tient dans son volet`, async ({ app, page }) => {
      await page.setViewportSize({ width: w, height: 560 })
      await app.open('scenario=files')
      await page.getByText('1,3 Mo').waitFor()
      const tools = page.locator('#request-panel > .tools')
      expect(await tools.evaluate((bar) => bar.scrollWidth <= bar.clientWidth)).toBe(true)
      // Un bouton qui déborde ferait défiler le volet entier en prenant le focus.
      await page.getByRole('button', { name: 'Ajouter un champ' }).focus()
      expect(await page.locator('.pane[data-zone=request]').evaluate((pane) => pane.scrollLeft)).toBe(0)
      expect((await page.locator('.weight').boundingBox())!.height).toBeLessThan(20)
      expect(await app.isReachable(page.getByRole('button', { name: 'Ajouter un champ' }))).toBe(true)
    })

  for (const [w, h] of [[1366, 768], [1440, 900], [1536, 864]] as const)
    test(`${w}x${h} : croix, refus et accord tiennent dans le volet, même quand la colonne des types fait défiler le tableau`, async ({ app, page }) => {
      await page.setViewportSize({ width: w, height: h })
      await app.open('scenario=files')
      const pane = page.locator('.pane[data-zone=request]')
      const fits = async (target: Locator) => {
        const [box, frame] = [(await target.boundingBox())!, (await pane.boundingBox())!]
        return box.x >= frame.x && box.x + box.width <= frame.x + frame.width
      }
      const cross = page.getByRole('button', { name: 'Retirer photo' })
      await cross.waitFor()
      expect(await fits(cross)).toBe(true)
      expect(await app.isReachable(cross)).toBe(true)
      const types = page.getByRole('button', { name: 'Type de contenu de chaque champ' })
      const field = page.getByLabel('Fichier 1 de photo', { exact: true })
      const trouble = page.locator('.trouble')
      const check = async () => {
        await field.fill('/home/moi/.local/share/iamapi/coffre.bin')
        await expect(trouble).toContainText('Aucun accord')
        expect(await fits(trouble)).toBe(true)
        await field.fill('/home/moi/Images/enseigne.png')
        const allow = page.getByRole('button', { name: 'Autoriser ce fichier' })
        await expect(allow).toBeVisible()
        expect(await fits(trouble)).toBe(true)
        expect(await fits(allow)).toBe(true)
        expect(await app.isReachable(allow)).toBe(true)
      }
      await check()
      if ((await types.getAttribute('aria-pressed')) === 'false') await types.click()
      await check()
      // Les gestes d'une ligne restent au bord ; au clavier, un champ qui passe dessous vient à côté.
      const kind = page.getByRole('button', { name: 'photo : champ fichier' })
      for (const target of [kind, cross]) expect(await app.isReachable(target)).toBe(true)
      const type = page.getByLabel('Type de contenu de photo', { exact: true })
      await type.focus()
      const [covered, edge] = [(await type.boundingBox())!, (await kind.boundingBox())!]
      expect(covered.x + covered.width).toBeLessThanOrEqual(edge.x)
      for (const target of [kind, cross]) expect(await app.isReachable(target)).toBe(true)
      await page.locator('.parts').evaluate((parts) => parts.scrollTo(9999, 0))
      expect(await fits(trouble)).toBe(true)
      expect(await fits(cross)).toBe(true)
    })

  test('1920 px : la place ne manque pas, les types écrits se voient d’eux-mêmes', async ({ app, page }) => {
    await page.setViewportSize({ width: 1920, height: 1080 })
    await app.open('scenario=files')
    await expect(page.getByLabel('Type de contenu de client', { exact: true })).toHaveValue('application/json')
    expect(await page.locator('.parts').evaluate((parts) => parts.scrollWidth <= parts.clientWidth)).toBe(true)
  })

  test('1100 px, fichier binaire refusé : l’icône reste sur la ligne de son texte', async ({ app, page }) => {
    await page.setViewportSize({ width: 1100, height: 700 })
    await app.open('scenario=files')
    await app.tab('Rembourser').click()
    await page.getByLabel('Chemin du fichier, ligne 1', { exact: true }).fill('/home/moi/Images/enseigne.png')
    await expect(page.locator('.trouble')).toContainText('hors du dossier')
    const [icon, text] = [(await page.locator('.trouble svg').first().boundingBox())!, (await page.locator('.trouble p').boundingBox())!]
    expect(Math.abs(icon.y - text.y)).toBeLessThan(5)
    expect(icon.x + icon.width).toBeLessThanOrEqual(text.x)
  })

  test('fichier changé : les deux tailles se lisent, dans la bulle si la barre les coupe', async ({ app, page }) => {
    await page.setViewportSize({ width: 1100, height: 700 })
    await app.open('scenario=files')
    await app.tab('Rembourser').click()
    await page.getByText('47,1 Ko').waitFor()
    await page.evaluate(() => {
      dispatchEvent(new CustomEvent('fake-disk', { detail: { path: '/home/moi/projets/boutique/pieces/devis-118.pdf', size: 61_440 } }))
      dispatchEvent(new Event('focus'))
    })
    await expect(page.locator('#request-panel .state')).toHaveAttribute('data-tip', /47,1 Ko, puis 60 Ko/)
    await expect(page.locator('#request-panel .state')).toContainText('Changé')
  })
})

test('menu de l’arbre : tous les intitulés commencent au même endroit', async ({ app, page }) => {
  await app.open()
  await app.row('Clients').first().click({ button: 'right' })
  const starts = await page.getByRole('menuitem').locator('.label').evaluateAll((labels) => labels.map((label) => Math.round(label.getBoundingClientRect().left)))
  expect(starts.length).toBeGreaterThan(6)
  expect(new Set(starts).size).toBe(1)
})
