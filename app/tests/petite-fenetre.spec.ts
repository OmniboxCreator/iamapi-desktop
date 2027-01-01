// Zoom de 200 % (D-A11Y-02) et plus petite fenêtre permise : tout reste à portée de clic. Un zoom de webview divise la
// taille de la fenêtre, en pixels CSS : 1440x900 devient 720x450.

import type { Locator } from '@playwright/test'
import { expect, test } from './page'

for (const [width, height] of [[880, 560], [720, 450], [550, 350]] as const) {
  test.describe(`${width}x${height}`, () => {
    test.use({ viewport: { width, height } })

    test('adresse, envoi, bandeaux', async ({ app, page }) => {
      await app.open('scenario=conflict')
      await app.environment('Production')
      expect((await app.address.boundingBox())!.width).toBeGreaterThan(180)
      for (const target of [app.address, page.locator('.send').first(), page.getByRole('button', { name: 'Revenir à Recette' })]) expect(await app.isReachable(target), String(target)).toBe(true)
      await app.address.fill('{{host}}/x')
      const take = page.getByRole('button', { name: 'Prendre celle du disque' })
      await expect(take).toBeVisible()
      expect(await app.isReachable(take)).toBe(true)
    })

    test('lire une réponse et élargir l’arbre', async ({ app, page }) => {
      await app.open()
      await app.press('Control+Enter')
      await expect(app.status).toContainText('201')
      const text = page.locator('[data-zone=response] .rows')
      await text.scrollIntoViewIfNeeded()
      expect((await text.boundingBox())!.height).toBeGreaterThan(80)
      expect(await app.isReachable(text)).toBe(true)
      const splitter = page.getByRole('separator', { name: 'Largeur des collections' })
      expect(Number(await splitter.getAttribute('aria-valuemax'))).toBeGreaterThan(Number(await splitter.getAttribute('aria-valuemin')))
    })

    test('exécuter un dossier : lancer, cocher, lire le bilan', async ({ app, page }) => {
      await app.open('scenario=series')
      await app.row('Boutique').click({ button: 'right' })
      await page.getByRole('menuitem', { name: 'Exécuter…' }).click()
      const launch = page.locator('#series-start')
      expect(await app.isReachable(launch)).toBe(true)
      const items = page.getByRole('listbox', { name: 'Requêtes à exécuter' })
      await items.scrollIntoViewIfNeeded()
      expect((await items.boundingBox())!.height).toBeGreaterThan(80)
      const options = page.getByRole('button', { name: /^Options/ })
      await options.click()
      const lanes = page.getByLabel('Itérations de front')
      await lanes.scrollIntoViewIfNeeded()
      expect(await app.isReachable(lanes)).toBe(true)
      await options.click()
      await app.press('Control+Enter')
      const again = page.getByRole('button', { name: 'Relancer' })
      await again.scrollIntoViewIfNeeded()
      for (const target of [again, page.getByRole('button', { name: 'Rapport…' })]) expect(await app.isReachable(target), String(target)).toBe(true)
      const entries = page.getByRole('listbox', { name: 'Requêtes de la série' })
      await entries.scrollIntoViewIfNeeded()
      expect((await entries.boundingBox())!.height).toBeGreaterThan(80)
      await entries.getByRole('option', { name: 'Joindre la banque' }).click()
      const back = page.getByRole('button', { name: 'Retour à la liste' })
      expect(await app.isReachable(back)).toBe(true)
    })

    test('dialogues : boutons et champ visibles, même avec beaucoup de dossiers', async ({ app, page }) => {
      await app.open('scenario=tree')
      await app.press('Control+n')
      await expect(app.address).toBeFocused()
      await app.type('https://a.example/x')
      await app.press('Control+s')
      for (const name of ['Enregistrer', 'Annuler']) expect(await app.isReachable(app.question.getByRole('button', { name })), name).toBe(true)
      await app.press('Escape', 'Control+k')
      const field = app.question.getByRole('combobox')
      await app.press(...Array<string>(9).fill('ArrowDown'))
      expect(await app.isReachable(field)).toBe(true)
      expect(await app.isReachable(page.locator('.option[aria-selected=true]'))).toBe(true)
    })

    test('copie, coffre à créer, éditeur d’environnement : tout s’atteint', async ({ app, page }) => {
      await app.open('scenario=copied')
      await page.getByRole('button', { name: 'Répondre' }).click()
      expect(await app.isReachable(app.question.getByRole('button', { name: 'Plus tard' }))).toBe(true)
      const last = app.question.getByRole('button', { name: 'boutique-avant-la-migration' })
      await last.scrollIntoViewIfNeeded()
      expect(await app.isReachable(last)).toBe(true)
      await app.open('vault=none')
      await page.getByRole('contentinfo').getByRole('button', { name: 'Coffre indisponible' }).click()
      const create = app.question.getByRole('button', { name: 'Créer le coffre' })
      await create.scrollIntoViewIfNeeded()
      expect(await app.isReachable(create)).toBe(true)
      await app.press('Escape')
      await app.open('scenario=inherited')
      await app.press('Control+e')
      await page.getByRole('menuitem', { name: 'Modifier les environnements' }).click()
      for (const target of [page.getByLabel('Valeur de host'), page.getByLabel('Demander avant d’écrire'), page.getByRole('button', { name: 'Production' })]) {
        await target.scrollIntoViewIfNeeded()
        expect(await app.isReachable(target), String(target)).toBe(true)
      }
    })

    test('composer : complétion, extraction, fichiers, OAuth 2.0 et proxy s’atteignent', async ({ app, page }) => {
      const reach = async (target: Locator) => {
        await target.scrollIntoViewIfNeeded()
        expect(await app.isReachable(target), String(target)).toBe(true)
      }
      await app.open('proxy=proxy.interne.example:3128')
      await reach(page.getByRole('button', { name: 'Accepter ce proxy' }))
      await app.address.fill('{{')
      await reach(page.getByRole('option').last())
      await app.press('Escape', 'Control+a', 'F2')
      await app.address.fill('https://a.example/x')
      await app.press('Control+a', 'F2')
      await reach(app.question.getByRole('button', { name: 'Extraire' }))
      await app.open('scenario=files')
      await page.getByLabel('Fichier 1 de photo', { exact: true }).scrollIntoViewIfNeeded()
      await page.getByLabel('Fichier 1 de photo', { exact: true }).focus()
      for (const name of ['Choisir un autre fichier', 'photo : champ fichier', 'Retirer photo']) await reach(page.getByRole('button', { name }).first())
      await app.open('scenario=oauth')
      await app.requestTab(width < 1200 ? 'Auth' : 'Authentification').click()
      await reach(page.getByRole('button', { name: 'Obtenir un jeton' }))
    })

    test('régler et importer : chaque champ et chaque bouton s’atteint', async ({ app, page }) => {
      const reach = async (target: Locator) => {
        await target.scrollIntoViewIfNeeded()
        expect(await app.isReachable(target), String(target)).toBe(true)
      }
      const button = (name: string) => app.question.getByRole('button', { name })
      await app.open('manual=proxy.interne.example&password=1')
      await app.press('Control+,')
      await app.question.getByRole('tab', { name: 'Proxy' }).click()
      for (const target of [page.getByLabel('Exceptions'), button('Remplacer'), button('Oublier'), button('Enregistrer'), app.question.getByRole('tab', { name: 'À propos' })]) await reach(target)
      await button('Un script').click()
      for (const target of [page.getByLabel('Script (PAC)'), button('Choisir un fichier…'), button('Le proxy du système')]) await reach(target)
      await app.press('Escape', 'Control+Shift+C')
      await app.question.getByRole('table').waitFor()
      for (const target of [button('Tout supprimer'), button('Afficher la valeur de session'), button('Supprimer __Host-sso'), button('Fermer')]) await reach(target)
      await button('Ajouter').click()
      for (const target of [app.question.getByRole('button', { name: 'Lax' }), page.getByLabel('Nom'), button('Enregistrer')]) await reach(target)
      await app.press('Escape')
      await app.question.getByRole('table').waitFor()
      await app.press('Escape', 'Control+k')
      await app.type('importer')
      await app.press('Enter')
      await app.question.getByRole('listbox').waitFor()
      await reach(app.question.getByRole('option').last())
      for (const target of [page.getByLabel('Nom'), app.question.getByText('Supervision'), button('Non repris'), button('Importer')]) await reach(target)
    })
  })
}

test('l’arbre se resserre avec la fenêtre tant qu’il n’a pas été réglé', async ({ app, page }) => {
  await app.open()
  const width = async () => Math.round((await page.locator('[data-zone=tree]').boundingBox())!.width)
  expect(await width()).toBe(268)
  await page.setViewportSize({ width: 1100, height: 700 })
  await expect.poll(width).toBe(226)
})

test('la barre d’état ne coupe ni une touche ni un mot, message affiché ou non', async ({ app, page }) => {
  await app.open('fail=docSave:ui.secret_in_clear')
  const message = page.locator('footer .message')
  for (const [size, isFailing] of [[1440, false], [1440, true], [1100, true], [900, true], [720, true]] as const) {
    await page.setViewportSize({ width: size, height: 700 })
    if (isFailing && !(await message.count())) {
      await app.address.fill('{{host}}/x')
      await app.press('Control+s')
      await expect(message).toContainText('Un secret est écrit en clair')
    }
    const cut = await page.locator('.help').evaluate((help) => {
      const pane = help.getBoundingClientRect()
      return [...help.children].filter((child) => {
        const box = child.getBoundingClientRect()
        return box.top < pane.bottom - 2 && (box.left < pane.left - 1 || box.right > pane.right + 1)
      }).length
    })
    expect(cut, `${size} px`).toBe(0)
    if (isFailing && size > 1000) expect(await message.locator('.cut').evaluate((text) => text.scrollWidth <= text.clientWidth), `message à ${size} px`).toBe(true)
  }
})
