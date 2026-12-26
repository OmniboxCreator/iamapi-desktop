// Ce que tout dialogue doit à qui l'emploie : rendre la main au champ d'où il vient, ne pas se fermer par mégarde, dire ce
// qui change, et garder le focus pendant qu'un de ses boutons agit.

import type { Page } from '@playwright/test'
import { type App, expect, test } from './page'

const button = (app: App, name: string | RegExp) => app.question.last().getByRole('button', { name })
const footer = (page: Page) => page.getByRole('contentinfo').first()
/** Curseur dans la première variable de l'adresse. */
async function enterVariable(app: App) {
  await app.address.focus()
  await app.press('Home', 'ArrowRight', 'ArrowRight', 'ArrowRight')
}

test.describe('Échap', () => {
  test('ce que l’on tape ensuite arrive dans le champ d’où l’on venait', async ({ app }) => {
    await app.open()
    for (const [i, opening] of [['Control+k'], ['Control+Shift+C'], ['Control+,'], ['Home', 'ArrowRight', 'ArrowRight', 'ArrowRight', 'F2']].entries()) {
      await app.address.focus()
      await app.press('End', ...opening)
      await expect(app.question).toHaveCount(1)
      await app.press('Escape')
      await expect(app.question).toHaveCount(0)
      await app.press('End')
      await app.type(`/${i}`)
      await expect(app.address).toHaveValue(`{{host}}/clients${Array.from({ length: i + 1 }, (_, n) => `/${n}`).join('')}`)
    }
  })

  test('deux de suite, sur une question posée au-dessus d’un dialogue : chacun ne ferme que le sien', async ({ app, page }) => {
    await app.open()
    await app.requestTab('En-têtes').click()
    const field = page.getByLabel('Valeur de X-Debug')
    await field.focus()
    await app.press('End', 'Control+Shift+C')
    await button(app, 'Tout supprimer').focus()
    await app.press('Enter')
    await expect(app.question).toHaveCount(2)
    await app.press('Escape')
    await expect(app.question).toHaveCount(1)
    await app.press('Escape')
    await expect(app.question).toHaveCount(0)
    await app.type('234')
    await expect(field).toHaveValue('1234')
  })
})

test.describe('à la souris', () => {
  test('une sélection relâchée hors du cadre ne ferme rien ; un clic sur le fond, si', async ({ app, page }) => {
    await app.open('manual=proxy.interne.example')
    await app.press('Control+,')
    await app.question.getByRole('tab', { name: 'Proxy' }).click()
    const field = page.getByLabel('Hôte')
    const { x, y, width, height } = (await field.boundingBox())!
    await page.mouse.move(x + width - 20, y + height / 2)
    await page.mouse.down()
    await page.mouse.move(20, y + height / 2, { steps: 5 })
    await page.mouse.up()
    await page.waitForTimeout(100)
    await expect(app.question).toHaveCount(1)
    await expect(field).toHaveValue('proxy.interne.example')
    await page.mouse.click(20, 400)
    await expect(app.question).toHaveCount(0)
  })
})

test.describe('annonces', () => {
  /** Le reste de la page est inerte sous un dialogue : seule une région du dialogue lui-même se lit. */
  const inside = (app: App) => app.question.last().locator('[aria-live=polite]')

  test('ce qui change pendant qu’un dialogue est ouvert se dit dans le sien', async ({ app, page }) => {
    await app.open()
    await app.press('Control+k')
    await expect(inside(app)).toHaveText('')
    await app.type('clizzz')
    await expect(inside(app)).toHaveText('Aucun résultat.')
    await app.press('Escape', 'Control+Shift+C')
    // Pas ce qui s'est dit avant lui : inséré déjà rempli, il ne serait pas lu.
    await expect(inside(app)).toHaveText('')
    await page.getByLabel('Site ou nom').fill('sso')
    await expect(inside(app)).toHaveText('1 résultat')
    await button(app, 'Supprimer __Host-sso').click()
    await expect(inside(app)).toHaveText('1 cookie supprimé')
  })

  test('filtrer les cookies avant que la liste arrive : le compte l’attend, jamais « 0 résultat »', async ({ app, page }) => {
    await app.open('delay=cookiesList:600')
    await app.press('Control+Shift+C')
    await app.question.waitFor()
    await app.type('sso')
    await expect(page.getByLabel('Site ou nom')).toHaveValue('sso')
    await expect(inside(app)).not.toHaveText(/^0/)
    await expect(inside(app)).toHaveText('1 résultat')
    await expect(button(app, 'Supprimer __Host-sso')).toBeVisible()
  })

  test('filtrer l’arbre avant qu’il soit lu : même règle, et l’écran ne dit pas non plus « aucun résultat »', async ({ app, page }) => {
    await app.open('delay=collectionTree:1000')
    await page.getByLabel('Filtrer les collections').focus()
    await app.type('lister')
    await expect(page.getByText('Rien ne correspond à')).toHaveCount(0)
    await expect(app.said).toHaveText('2 requêtes')
    // Illisible, il ne se fait plus attendre : le filtre répond quand même.
    await app.open('fail=collectionTree:store.unreachable')
    await page.getByLabel('Filtrer les collections').focus()
    await app.type('lister')
    await expect(page.getByText('Rien ne correspond à')).toBeVisible()
    await expect(app.said).toHaveText(/^0 requête/)
  })

  test('la fin d’un import se dit, rapport ouvert', async ({ app }) => {
    await app.open()
    await app.press('Control+k')
    await app.type('importer un fichier')
    await app.press('Enter')
    await app.question.getByRole('listbox').waitFor()
    await button(app, 'Importer').click()
    await expect(inside(app)).toHaveText('Import terminé')
  })

  test('un élément coupé se dit, et y renoncer aussi', async ({ app, page }) => {
    await app.open()
    await app.row('Modifier un client').focus()
    await app.press('Control+x')
    await expect(app.row('Modifier un client')).toHaveAccessibleName(/coupé/)
    await app.press('Escape')
    await expect(app.said).toHaveText('Déplacement abandonné')
    await expect(footer(page)).not.toContainText('coupé')
    await expect(app.row('Modifier un client')).not.toHaveAccessibleName(/coupé/)
  })
})

test.describe('un bouton qui agit garde le focus', () => {
  test('modifier une valeur, refusé deux fois : la raison est rattachée au champ, et redite', async ({ app }) => {
    await app.open('fail=variableSave:ui.doc_draft_open&delay=variableSave:200')
    await enterVariable(app)
    await app.press('F2')
    const save = button(app, 'Enregistrer')
    await save.focus()
    // Un second appui pendant le premier ne compte pas.
    await app.press('Enter', 'Enter')
    await expect(app.question.getByRole('alert')).toBeVisible()
    await expect(save).toBeFocused()
    await expect(app.question.getByLabel('Valeur')).toHaveAttribute('aria-invalid', 'true')
    await expect(app.question.getByLabel('Valeur')).toHaveAccessibleDescription(/modifications non enregistrées/)
    await app.press('Enter')
    await expect(app.question.getByRole('alert')).toHaveCount(0)
    await expect(app.question.getByRole('alert')).toBeVisible()
    await expect(save).toBeFocused()
  })

  test('enregistrer sous, validé deux fois : un seul fichier', async ({ app, page }) => {
    await app.open('delay=docSaveAs:400')
    await app.press('Control+n')
    await expect(app.address).toHaveValue('')
    await app.type('https://a.example/unique')
    await app.press('Control+s')
    await app.question.waitFor()
    await app.press('Enter', 'Enter')
    await expect(app.question).toHaveCount(0)
    await expect(footer(page)).toContainText('enregistrée')
    await expect(app.row('unique')).toHaveCount(1)
  })

  test('zoomer jusqu’au bout, au clavier', async ({ app }) => {
    await app.open()
    await app.press('Control+,')
    const larger = button(app, 'Agrandir')
    await larger.focus()
    for (let i = 0; i < 12; i++) await app.press('Enter')
    await expect(app.question).toContainText('200')
    await expect(larger).toBeFocused()
    await expect(larger).toHaveAttribute('aria-disabled', 'true')
  })

  test('à qui sont ces secrets : la réponse refusée garde son bouton', async ({ app, page }) => {
    await app.open('scenario=renewed&fail=collectionReclaim:secrets.busy&delay=collectionReclaim:100')
    await page.getByRole('button', { name: 'Répondre' }).click()
    await button(app, 'Reprendre ces secrets').focus()
    await app.press('Enter')
    await expect(app.question.getByRole('alert')).toBeVisible()
    await expect(button(app, 'Reprendre ces secrets')).toBeFocused()
  })
})

test.describe('un nom vide se refuse partout de la même façon', () => {
  const refused = async (app: App, name = 'Nom') => {
    await app.press('Enter')
    const field = app.question.getByLabel(name)
    await expect(app.question.getByRole('alert')).toHaveText('Donnez un nom.')
    await expect(field).toBeFocused()
    await expect(field).toHaveAccessibleDescription('Donnez un nom.')
  }

  test('nouvel environnement, enregistrer sous, importer', async ({ app, page }) => {
    await app.open()
    await app.press('Control+e', 'End', 'Enter')
    await refused(app)
    await app.type('Recette')
    await app.press('Enter')
    await expect(app.question.getByRole('alert')).toContainText('« Recette » existe déjà')
    await app.press('Escape', 'Control+n')
    await expect(app.address).toHaveValue('')
    await app.press('Control+s')
    await app.question.waitFor()
    await page.getByLabel('Nom').fill(' ')
    await refused(app)
    await app.press('Escape', 'Control+k')
    await app.type('importer un fichier')
    await app.press('Enter')
    await app.question.getByRole('listbox').waitFor()
    await page.getByLabel('Nom').fill('')
    await refused(app)
    await page.getByLabel('Nom').fill('Achats')
    await app.press('Enter')
    await expect(app.question).toContainText('9 requêtes importées')
  })
})

test.describe('modifier une valeur, depuis le champ', () => {
  for (const [width, height] of [[1440, 900], [1100, 700]] as const)
    test(`${width}x${height} : F2, Entrée, puis un clic sur un onglet du volet : la bulle n’est pas revenue le couvrir`, async ({ app, page }) => {
      await page.setViewportSize({ width, height })
      await app.open()
      for (const [i, answer] of ['Enter', 'Escape'].entries()) {
        await enterVariable(app)
        await expect(page.locator('.tip')).toBeVisible()
        await app.press('F2')
        await app.question.waitFor()
        await app.press('End')
        await app.type('/v2')
        await app.press(answer)
        await expect(app.question).toHaveCount(0)
        await expect(app.address).toBeFocused()
        const tab = app.requestTab(['En-têtes', 'Authentification'][i]!)
        await tab.click({ timeout: 3000 })
        await expect(tab).toHaveAttribute('aria-selected', 'true')
      }
      // Reprise au clavier, elle se montre de nouveau.
      await enterVariable(app)
      await expect(page.locator('.tip')).toBeVisible()
    })

  test('les trois boutons du pied tiennent sur un rang, même pour un environnement au nom long', async ({ app, page }) => {
    const foot = app.question.locator('.foot')
    const open = async () => {
      await enterVariable(app)
      await app.press('F2')
      await app.question.waitFor()
      const tops = await foot.getByRole('button').evaluateAll((buttons) => buttons.map((each) => Math.round(each.getBoundingClientRect().top)))
      expect(tops).toHaveLength(3)
      expect(new Set(tops).size).toBe(1)
      expect(await foot.evaluate((element) => element.scrollWidth <= element.clientWidth)).toBe(true)
    }
    await app.open()
    await open()
    const holder = () => foot.getByRole('button', { name: /^Ouvrir/ })
    expect(await holder().evaluate((element) => [element, ...element.children].every((part) => part.scrollWidth <= part.clientWidth + 1))).toBe(true)
    await app.press('Escape', 'Control+k')
    await app.type('modifier environnement recette')
    await app.press('Enter')
    await page.getByRole('button', { name: 'Renommer « Recette »' }).click()
    const long = 'Recette du client Atelier des Tilleuls, région Nord et Est'
    await app.type(long)
    await app.press('Enter')
    await expect(page.getByRole('button', { name: `Renommer « ${long} »` })).toBeFocused()
    await app.tab('Créer un client').click()
    await open()
    await expect(holder()).toHaveAccessibleName(`Ouvrir : environnement ${long}`)
  })
})

test('une valeur vide se refuse à son champ, dans la langue de l’application', async ({ app, page }) => {
  await app.open('scenario=missing')
  await app.press('Control+Enter')
  await page.getByLabel('Valeur pour Recette').waitFor()
  await app.press('Enter')
  await expect(page.locator('[data-zone=response]').getByRole('alert')).toHaveText('Saisissez une valeur.')
  await app.requestTab('Authentification').click()
  await page.getByRole('button', { name: /^Type/ }).click()
  await page.getByRole('menuitemradio', { name: 'Jeton Bearer' }).click()
  await page.getByLabel('Jeton', { exact: true }).fill('{{jeton}}')
  await app.press('Home', 'ArrowRight', 'ArrowRight', 'ArrowRight', 'F2')
  await app.question.waitFor()
  await app.press('Enter')
  await expect(app.question.getByRole('alert')).toHaveText('Saisissez une valeur.')
  await expect(app.question.getByLabel('Valeur')).toHaveAccessibleDescription(/^Saisissez une valeur\./)
})

test.describe('questions sur les secrets', () => {
  test('le coffre fermé se demande par-dessus « à qui sont ces secrets », qui aboutit ensuite', async ({ app, page }) => {
    await app.open('scenario=renewed&vault=locked')
    await page.getByRole('button', { name: 'Répondre' }).click()
    await button(app, 'Reprendre ces secrets').click()
    await page.getByLabel('Phrase de passe').fill('cheval agrafe batterie')
    await app.press('Enter')
    await expect(app.question).toHaveCount(0)
    await expect(footer(page)).toContainText('repris')
  })

  test('importer dans une copie pas encore identifiée pose la question, puis l’import finit', async ({ app, page }) => {
    await app.open('scenario=cloned')
    await app.row('Boutique').focus()
    await app.press('Shift+F10')
    await page.getByRole('menuitem', { name: 'Importer un fichier ici' }).click()
    await app.question.getByRole('listbox').waitFor()
    await button(app, 'Importer').click()
    await button(app, 'Les deux partagent leurs secrets').click()
    await expect(app.question).toHaveCount(1)
    await expect(app.question).toContainText('9 requêtes importées')
  })

  test('la question se lit entière : les dossiers en cause, ou combien de secrets', async ({ app, page }) => {
    await app.open('scenario=copied')
    await page.getByRole('button', { name: 'Répondre' }).click()
    await expect(app.question).toHaveAccessibleDescription(/\/home\/moi\/projets\/boutique.*\/media\/disque-usb\/projets\/boutique/)
    await app.open('scenario=renewed')
    await page.getByRole('button', { name: 'Répondre' }).click()
    await expect(app.question).toHaveAccessibleDescription(/\/home\/moi\/projets\/boutique.*3 secrets/)
  })
})

test('« Annuler » écrit sa touche dans tous les dialogues', async ({ app, page }) => {
  const cancel = () => expect(button(app, 'Annuler').locator('kbd')).toHaveText('Échap')
  await app.open('vault=locked')
  await footer(page).getByRole('button', { name: 'Coffre verrouillé' }).click()
  await cancel()
  await app.press('Escape', 'Control+,')
  await cancel()
  await app.press('Escape', 'Control+Shift+C')
  await button(app, 'Ajouter').click()
  await cancel()
  await app.press('Escape')
  await app.question.getByRole('table').waitFor()
  await app.press('Escape')
  await enterVariable(app)
  await app.press('F2')
  await cancel()
  await app.press('Escape', 'Control+n')
  await expect(app.address).toHaveValue('')
  await app.press('Control+s')
  await cancel()
})
