// Lire, parcourir et copier une réponse, petite ou affichée par portions.

import type { Locator } from '@playwright/test'
import { type App, expect, test } from './page'

async function send(app: App, path: string) {
  await app.press('Control+n')
  await expect(app.address).toBeFocused()
  await app.type(`{{host}}${path}`)
  await app.press('Enter')
  await expect(app.status).toContainText('200')
}
/** Envoie une mesure de cette taille et rend le texte de la réponse. */
async function measure(app: App, megabytes: number, note = ''): Promise<Locator> {
  await app.open()
  await send(app, `/mesures?mo=${megabytes}&note=${note}`)
  const text = app.page.locator('[data-zone=response] .cm-content')
  await text.locator('.cm-line').first().waitFor()
  return text
}
/** Numéro de la ligne du curseur, lu dans la marge. */
const caretLine = (app: App) =>
  app.page.evaluate(() => {
    const line = document.querySelector('[data-zone=response] .cm-activeLine')
    if (!line) return null
    const box = line.getBoundingClientRect()
    const pane = document.querySelector('.rows-scroller')!.getBoundingClientRect()
    const number = [...document.querySelectorAll('[data-zone=response] .cm-lineNumbers .cm-gutterElement')].find((other) => other.textContent && Math.abs(other.getBoundingClientRect().top - box.top) < 2)
    return box.top >= pane.top - 1 && box.bottom <= pane.bottom + 1 ? Number(number?.textContent) : null
  })

test('grande réponse au clavier : le curseur avance d’une ligne, d’une page, jusqu’au bout', async ({ app }) => {
  const text = await measure(app, 1)
  await text.focus()
  await app.press(...Array<string>(120).fill('ArrowDown'))
  await expect.poll(() => caretLine(app)).toBe(121)
  await app.press(...Array<string>(180).fill('ArrowDown'))
  await expect.poll(() => caretLine(app)).toBe(301)
  const page = (await text.evaluate(() => Math.floor(document.querySelector('.rows-scroller')!.clientHeight / 20))) - 1
  await app.press('PageDown', 'PageDown', 'PageDown')
  await expect.poll(() => caretLine(app)).toBe(301 + 3 * page)
  await app.press('PageUp')
  await expect.poll(() => caretLine(app)).toBe(301 + 2 * page)
  await app.press('Control+End')
  await expect(text.locator('.cm-line').last()).toHaveText('}')
  await expect.poll(() => caretLine(app)).toBeGreaterThan(50_000)
  await app.press('Control+Home')
  await expect.poll(() => caretLine(app)).toBe(1)
  await app.press('ArrowDown', 'End', 'ArrowRight')
  await expect.poll(() => caretLine(app)).toBe(3)
})

test('grande réponse : tout sélectionner copie tout, une sélection étendue copie ce passage', async ({ app, page }) => {
  const text = await measure(app, 0.2)
  await text.focus()
  await app.press('Control+a', 'Control+c')
  await expect.poll(async () => (await app.clipboard()).split('\n').length).toBeGreaterThan(15_000)
  const whole = await app.clipboard()
  expect(() => JSON.parse(whole)).not.toThrow()
  await app.press('Control+Home', ...Array<string>(200).fill('Shift+ArrowDown'), 'Control+c')
  await expect.poll(app.clipboard).toBe(`${whole.split('\n').slice(0, 200).join('\n')}\n`)
  await page.getByRole('button', { name: 'Texte brut' }).click()
  await expect(text.locator('.cm-line').first()).toContainText('"total"')
  const pane = page.locator('.rows-scroller')
  expect(await pane.evaluate((element) => element.scrollWidth <= element.clientWidth)).toBe(true)
  await text.focus()
  await app.press('Control+Home', 'Shift+ArrowDown', 'Shift+ArrowDown', 'Shift+ArrowDown', 'Control+c')
  // Trois rangées d'une seule et même ligne : aucun saut ajouté.
  const compact = whole.replace(/\n\s*/g, '').replaceAll('": ', '":')
  await expect.poll(async () => (await app.clipboard()).length).toBeLessThan(1000)
  const copied = await app.clipboard()
  expect(copied.length).toBeGreaterThan(120)
  expect(compact.startsWith(copied)).toBe(true)
})

test('une sélection à la souris garde son départ quand la suite se charge', async ({ app, page }) => {
  const text = await measure(app, 0.2)
  const first = (await text.locator('.cm-line').nth(1).boundingBox())!
  const pane = (await page.locator('.rows-scroller').boundingBox())!
  await page.mouse.move(first.x + 1, first.y + 10)
  await page.mouse.down()
  await page.mouse.move(first.x + 40, pane.y + pane.height - 30)
  await page.mouse.wheel(0, 4000)
  await page.waitForTimeout(300)
  await page.mouse.move(first.x + 60, pane.y + pane.height - 60, { steps: 4 })
  await page.mouse.up()
  await app.press('Control+c')
  await expect.poll(async () => (await app.clipboard()).split('\n').length).toBeGreaterThan(200)
  expect((await app.clipboard()).trimStart()).toMatch(/^"total":/)
})

test('texte brut : replié dans le volet, comme la maquette', async ({ app, page }) => {
  await app.open()
  await app.press('Control+Enter')
  await expect(app.status).toContainText('201')
  await page.getByRole('button', { name: 'Texte brut' }).click()
  const line = page.locator('[data-zone=response] .cm-line').first()
  await expect(line).toContainText('"reference"')
  const pane = (await page.locator('[data-zone=response]').boundingBox())!
  const box = (await line.boundingBox())!
  expect(box.width).toBeLessThanOrEqual(pane.width)
  expect(box.height).toBeGreaterThan(200)
})

test('la position de lecture et les plis se retrouvent', async ({ app, page }) => {
  await app.open()
  await app.press('Control+Enter')
  await expect(app.status).toContainText('201')
  await page.locator('.fold').nth(1).click()
  await expect(page.locator('.folded')).toHaveCount(1)
  const scroller = page.locator('[data-zone=response] .cm-scroller')
  await scroller.evaluate((element) => (element.scrollTop = 300))
  await app.responseTab('Chronologie').click()
  await app.responseTab('Corps').click()
  await expect(page.locator('.folded')).toHaveCount(1)
  await expect.poll(() => scroller.evaluate((element) => element.scrollTop)).toBe(300)
  await app.press('Control+1', 'Control+2')
  await expect(page.locator('.folded')).toHaveCount(1)
  await expect.poll(() => scroller.evaluate((element) => element.scrollTop)).toBe(300)
})

test('l’éditeur retrouve son défilement', async ({ app, page }) => {
  await page.setViewportSize({ width: 1100, height: 560 })
  await app.open()
  const scroller = page.locator('[data-zone=request] .cm-scroller')
  await scroller.evaluate(async (element) => {
    element.scrollTop = 80
    await new Promise((done) => element.addEventListener('scroll', done, { once: true }))
  })
  await app.press('Control+1', 'Control+2')
  await expect.poll(() => scroller.evaluate((element) => element.scrollTop)).toBe(80)
})

test('chercher, puis changer de forme : le résultat est celui de la vue affichée, sans boucle', async ({ app, page }) => {
  await app.open('delay=responseSearch:300,responseView:350')
  await app.press('Control+Enter')
  await expect(app.status).toContainText('201')
  await page.locator('[data-zone=response] .cm-line').first().waitFor()
  await app.press('Control+f')
  await app.type('client')
  await expect(page.getByText('1 sur 3')).toBeVisible()
  await app.press('F3')
  await page.getByRole('button', { name: 'Texte brut' }).click()
  await expect(page.locator('.cm-searchMatch')).toHaveText('client')
  await expect(page.getByText(/^[12] sur 3/)).toBeVisible()
})

test('chercher dans une réponse immense amène le résultat à l’écran', async ({ app, page }) => {
  test.slow()
  // Une image dessinée sans attendre l'événement de défilement, comme sur un poste chargé.
  await page.addInitScript(() => (window.requestAnimationFrame = (draw) => window.setTimeout(() => draw(performance.now()))))
  // Deux millions de rangées dans une haute fenêtre : le défilement est proportionnel, et une erreur d'un demi-écran en pixels
  // sort de la portion chargée.
  await page.setViewportSize({ width: 1440, height: 2400 })
  await app.open()
  await send(app, '/mesures?mo=26')
  await page.getByRole('button', { name: 'Afficher', exact: true }).click()
  await expect(page.locator('.rows-scroller .cm-line').first()).toHaveText('{', { timeout: 20_000 })
  await app.press('Control+f')
  const query = page.getByLabel('Rechercher dans la réponse').last()
  const found = page.locator('.rows-scroller .cm-searchMatch')
  for (const text of ['"id": 200000', '"id": 100001', '"id": 0', '"id": 290000']) {
    await query.fill(text)
    await expect(found).toHaveText(text, { timeout: 20_000 })
    await expect.poll(() => app.isReachable(found), text).toBe(true)
  }
  // Déjà chargé, juste sous l'écran : l'éditeur peut se mesurer avant d'être replacé.
  await page.setViewportSize({ width: 1440, height: 900 })
  for (const text of ['"id": 0', '"id": 5', '"id": 11']) {
    await query.fill(text)
    await expect(found).toHaveText(text, { timeout: 20_000 })
    await page.waitForTimeout(300)
    expect(await app.isReachable(found), text).toBe(true)
  }
})

test('chercher encore pendant qu’un passage se déplie montre le dernier résultat', async ({ app, page }) => {
  await app.open('delay=responseRows:300')
  await send(app, '/mesures?mo=1')
  await page.locator('[data-zone=response] .fold').first().click()
  await expect(page.locator('.folded')).toBeVisible()
  await app.press('Control+f')
  const query = page.getByLabel('Rechercher dans la réponse').last()
  await query.fill('"total"')
  await page.waitForTimeout(100)
  await query.fill('"id": 3000')
  const found = page.locator('.rows-scroller .cm-searchMatch')
  await expect(found).toHaveText('"id": 3000')
  await page.waitForTimeout(700)
  expect(await app.isReachable(found)).toBe(true)
})

test('chercher au bout d’une longue ligne y mène', async ({ app, page }) => {
  await measure(app, 0.2, `${'x'.repeat(280)}aiguille`)
  await app.press('Control+f')
  await app.type('aiguille')
  const found = page.locator('.rows-scroller .cm-searchMatch')
  await expect(found).toHaveText('aiguille')
  await expect.poll(() => app.isReachable(found)).toBe(true)
  await page.getByLabel('Rechercher dans la réponse').last().fill('"total"')
  await expect(found).toHaveText('"total"')
  await expect.poll(() => app.isReachable(found)).toBe(true)
})

test('une vue que Rust n’a plus se refait d’elle-même', async ({ app, page }) => {
  await app.open('fail=responseRows:ui.view_invalid:1')
  await app.press('Control+Enter')
  await expect(app.status).toContainText('201')
  await expect(page.locator('[data-zone=response] .cm-line').first()).toHaveText('{')
})

test('une image s’enregistre, comme une réponse qui ne s’affiche pas', async ({ app, page }) => {
  await app.open('fail=responseView:ui.view_too_large')
  const save = page.locator('[data-zone=response]').getByRole('button', { name: 'Enregistrer dans un fichier' })
  await send(app, '/photo')
  await expect(page.getByRole('img', { name: 'Image reçue' })).toBeVisible()
  const saved = page.waitForEvent('download')
  await save.click()
  await saved
  await send(app, '/sante')
  await expect(page.getByRole('heading', { name: 'Réponse illisible' })).toBeVisible()
  await expect(save).toBeVisible()
})

test('une forme arrivée après un nouveau choix ne prend pas sa place', async ({ app, page }) => {
  await app.open('delay=responseView:500')
  await app.press('Control+Enter')
  const first = page.locator('[data-zone=response] .cm-line').first()
  await expect(first).toHaveText('{')
  await page.getByRole('button', { name: 'Texte brut' }).click()
  await page.locator('[data-zone=response]').getByRole('button', { name: 'Mettre en forme' }).click()
  await page.waitForTimeout(800)
  await expect(first).toHaveText('{')
})

test('une forme refusée ne reste pas affichée à la place de la suivante', async ({ app, page }) => {
  await app.open('fail=responseView:ui.view_too_large:1')
  await app.press('Control+Enter')
  await expect(page.getByRole('heading', { name: 'Réponse illisible' })).toBeVisible()
  await expect(page.getByText('trop grande pour être affichée')).toBeVisible()
  await app.responseTab('Chronologie').click()
  await app.responseTab('Corps').click()
  await expect(page.locator('[data-zone=response] .cm-line').first()).toHaveText('{')
})

test('une vue interrompue ne se dit pas illisible : la forme demandée depuis s’affiche', async ({ app, page }) => {
  // Rust arrête la première en apprenant la seconde : la première est refusée alors que sa forme est de nouveau à l’écran.
  await app.open('fail=responseView:ui.cancelled:1&delay=responseView:300')
  await app.press('Control+Enter')
  await expect(app.status).toContainText('201')
  await app.responseTab('Chronologie').click()
  await app.responseTab('Corps').click()
  await expect(page.locator('[data-zone=response] .cm-line').first()).toHaveText('{')
  await page.waitForTimeout(500)
  await expect(page.getByRole('heading', { name: 'Réponse illisible' })).toHaveCount(0)
})

test('une recherche arrêtée se refait si c’est la dernière demandée, et ne se dit jamais', async ({ app, page }) => {
  const query = page.getByLabel('Rechercher dans la réponse').last()
  // D'un coup, la recherche arrêtée est la dernière ; lettre par lettre, c'en est une d'avant.
  for (const type of [() => query.fill('client'), () => app.type('client')]) {
    await app.open('fail=responseSearch:ui.cancelled:2')
    await app.press('Control+Enter')
    await page.locator('[data-zone=response] .cm-line').first().waitFor()
    await app.press('Control+f')
    await type()
    await expect(page.getByText('1 sur 3', { exact: true })).toBeVisible()
    await expect(page.locator('.cm-searchMatch')).toHaveText('client')
    await expect(page.getByText('Envoi annulé')).toHaveCount(0)
  }
})

test('une ligne coupée tient dans le volet, numéros et plis compris', async ({ app, page }) => {
  await app.open()
  await send(app, '/accueil')
  const pane = page.locator('.rows-scroller')
  const line = pane.locator('.cm-line').first()
  await expect(line).toContainText('<!doctype html>')
  expect((await line.textContent())!.length).toBeGreaterThan(50)
  expect(await pane.evaluate((element) => element.scrollWidth <= element.clientWidth)).toBe(true)
})

test('une recherche dépassée n’écrase pas la dernière demandée', async ({ app, page }) => {
  await app.open('delay=responseSearch:600:1')
  await app.press('Control+Enter')
  await page.locator('[data-zone=response] .cm-line').first().waitFor()
  await app.press('Control+f')
  await app.type('c')
  await page.waitForTimeout(100)
  await app.type('lient')
  const count = page.getByText('1 sur 3', { exact: true })
  await expect(count).toBeVisible()
  await page.waitForTimeout(700)
  await expect(count).toBeVisible()
})

test('effacer la réponse affichée : le volet redevient vide, l’envoi quitte la liste, le clavier reste là', async ({ app, page }) => {
  await app.open()
  await app.press('Control+Enter')
  await expect(app.status).toContainText('201')
  const recent = page.getByRole('region', { name: 'Derniers envois' })
  await expect(recent).toContainText('201')
  await page.getByRole('button', { name: 'Effacer la réponse' }).focus()
  await app.press('Enter')
  await expect(page.locator('[data-zone=response]')).toContainText('Pas encore de réponse')
  await expect(recent).toHaveCount(0)
  await expect(page.locator('[data-zone=response]')).toBeFocused()
  await expect(page.getByRole('button', { name: 'Effacer la réponse' })).toHaveCount(0)
  await app.press('Control+Enter')
  await expect(app.status).toContainText('201')
})
