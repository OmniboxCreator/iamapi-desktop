// À qui sont les secrets, et comment le coffre s'ouvre : rien n'est accessible avant la réponse, et rien n'est demandé
// sans qu'un geste en ait besoin.

import type { Page } from '@playwright/test'
import { type App, expect, test } from './page'

const PASSPHRASE = 'cheval agrafe batterie'
const footer = (page: Page) => page.getByRole('contentinfo').first()
const later = (app: App) => app.question.getByRole('button', { name: 'Plus tard' })
/** Valeur du secret « jeton », dans le volet Variables. */
const token = (app: App) => app.page.getByRole('row', { name: 'jeton' })

test.describe('copie ou déplacement', () => {
  test('les secrets attendent la réponse ; « partager » les rend, une fois', async ({ app, page }) => {
    await app.open('scenario=cloned')
    await app.requestTab('Variables').click()
    await expect(token(app)).toContainText('en attente de votre réponse')
    await expect(token(app).getByRole('button', { name: 'Afficher la valeur' })).toHaveCount(0)
    await page.getByRole('button', { name: 'Répondre' }).click()
    await expect(app.question).toContainText('/home/moi/projets/boutique-revue')
    await expect(app.question).toContainText('Toujours en place')
    await expect(app.question.getByRole('button', { name: 'Je l’ai déplacée' })).toHaveCount(0)
    // Entrée, tapée sans lire, ne donne aucun secret.
    await expect(later(app)).toBeFocused()
    await app.question.getByRole('button', { name: 'Les deux partagent leurs secrets' }).click()
    await expect(app.question).toHaveCount(0)
    await expect(page.locator('.banners')).not.toContainText('Boutique')
    await token(app).getByRole('button', { name: 'Afficher la valeur' }).click()
    await expect(page.getByText('rec-7f3a91c2')).toBeVisible()
  })

  test('« plus tard » laisse travailler ; un geste qui a besoin d’un secret repose la question et reprend', async ({ app, page }) => {
    await app.open('scenario=copied')
    await page.locator('.banners').getByRole('button', { name: 'Plus tard' }).click()
    await expect(page.locator('.banners')).not.toContainText('Boutique')
    await expect(app.row('Boutique')).toContainText('en attente de votre réponse')
    await app.address.fill('{{host}}/clients?x=1')
    await app.press('Control+s')
    await expect(footer(page)).toContainText('enregistrée')
    await app.press('Control+Enter')
    await expect(app.question).toContainText('copie ou déplacement')
    // Chaque dossier possible a sa réponse, écrit en entier.
    await app.question.getByRole('button', { name: '/home/moi/projets/anciens/boutique-avant-la-migration-de-novembre' }).click()
    await expect(app.status).toContainText('201')
  })

  test('« une copie » n’a aucun secret, et le dit', async ({ app, page }) => {
    await app.open('scenario=cloned')
    await app.row('Boutique').focus()
    await app.press('Shift+F10', 'Enter')
    await expect(app.question).toContainText('iamapi.json, partagé par Git, va changer')
    await app.question.getByRole('button', { name: 'C’est une copie' }).click()
    await expect(footer(page)).toContainText('ses secrets sont à saisir')
    await app.requestTab('Variables').click()
    await expect(token(app)).toContainText('sans valeur')
  })

  test('un refus garde la question ouverte, avec sa raison', async ({ app }) => {
    await app.open('scenario=cloned&fail=collectionIdentify:secrets.busy:1')
    await app.page.getByRole('button', { name: 'Répondre' }).click()
    const share = app.question.getByRole('button', { name: 'Les deux partagent leurs secrets' })
    await share.click()
    await expect(app.question.getByRole('alert')).toContainText('utilisé par une autre fenêtre')
    await share.click()
    await expect(app.question).toHaveCount(0)
  })

  test('identité changée : combien, lesquels, jamais leur valeur ; reprendre ou les laisser', async ({ app, page }) => {
    for (const [choice, expected] of [['Reprendre ces secrets', '••••'], ['Ne pas les reprendre', 'sans valeur']] as const) {
      await app.open('scenario=renewed')
      await app.requestTab('Variables').click()
      await expect(token(app)).toContainText('sans valeur')
      await page.getByRole('button', { name: 'Répondre' }).click()
      await expect(app.question).toContainText('3 secrets')
      await expect(app.question).toContainText('environnement Production')
      await expect(app.question).toContainText('dossier Clients')
      await app.question.getByRole('button', { name: choice }).click()
      await expect(app.question).toHaveCount(0)
      await expect(token(app)).toContainText(expected)
      await expect(app.row('Boutique')).not.toContainText('en attente')
    }
  })
})

test.describe('phrase de passe', () => {
  test('demandée au premier envoi qui en a besoin, pas au démarrage ; fausse, puis juste, l’envoi repart', async ({ app, page }) => {
    await app.open('vault=locked')
    await expect(footer(page).getByRole('button', { name: 'Coffre verrouillé' })).toBeVisible()
    await expect(app.question).toHaveCount(0)
    await expect(page.locator('.echo')).toContainText('{{jeton}} : Coffre verrouillé')
    await app.press('Control+Enter')
    const field = app.question.getByLabel('Phrase de passe')
    await expect(field).toBeFocused()
    await app.type('phrase-fausse')
    await app.press('Enter')
    await expect(app.question.getByRole('alert')).toContainText('incorrecte')
    await expect(field).toHaveValue('')
    await expect(field).toBeFocused()
    // Ni l'annulation ni la page ne la rendent.
    await app.press('Control+z')
    await expect(field).toHaveValue('')
    expect(await page.content()).not.toContain('phrase-fausse')
    await app.type(PASSPHRASE)
    await app.press('Enter')
    await expect(app.status).toContainText('201')
    await expect(footer(page)).toContainText('Coffre déverrouillé')
    expect(await page.content()).not.toContain(PASSPHRASE)
  })

  test('renoncer : rien n’est parti, l’écran dit pourquoi, et renvoyer redemande', async ({ app, page }) => {
    await app.open('vault=locked')
    await app.press('Control+Enter')
    await app.question.waitFor()
    await app.press('Escape')
    await expect(app.status).toContainText('Non envoyée')
    await expect(page.locator('[data-zone=response]')).toContainText('phrase de passe')
    await page.getByRole('button', { name: 'Renvoyer' }).click()
    await expect(app.question.getByLabel('Phrase de passe')).toBeFocused()
  })

  test('poste sans trousseau : deux fois la même, ce qu’un oubli coûte, puis le secret tapé est rangé', async ({ app, page }) => {
    await app.open('vault=none')
    await app.requestTab('Variables').click()
    await token(app).getByRole('button', { name: 'Remplacer la valeur' }).click()
    await app.type('mon-secret')
    await app.press('Enter')
    await expect(app.question).toContainText('n’a pas de trousseau')
    await expect(app.question).toContainText('Oubliée, elle ne se retrouve pas')
    await app.type('une')
    await app.press('Tab')
    await app.type('autre')
    await app.press('Enter')
    await expect(app.question.getByRole('alert')).toContainText('Les deux phrases diffèrent')
    await app.type(PASSPHRASE)
    await app.press('Tab')
    await app.type(PASSPHRASE)
    await app.press('Enter')
    await expect(footer(page)).toContainText('Valeur de jeton remplacée')
    await expect(footer(page)).toContainText('Coffre déverrouillé')
    await token(app).getByRole('button', { name: 'Afficher la valeur' }).click()
    await expect(page.getByText('mon-secret')).toBeVisible()
  })

  test('trousseau verrouillé : le déverrouiller puis réessayer suffit', async ({ app }) => {
    await app.open('vault=refused')
    await app.press('Control+Enter')
    await expect(app.question).toContainText('déverrouillez le trousseau')
    await app.question.getByRole('button', { name: 'Réessayer' }).click()
    await expect(app.status).toContainText('201')
  })

  test('trousseau verrouillé : « Réessayer » depuis la barre du bas l’interroge de nouveau, sans geste en attente', async ({ app, page }) => {
    await app.open('vault=refused')
    await footer(page).getByRole('button', { name: 'Coffre indisponible' }).click()
    await expect(app.question.locator('input')).toHaveCount(0)
    await app.press('Enter')
    await expect(app.question.getByRole('alert')).toHaveText('Toujours refusé.')
    await app.press('Enter')
    await expect(app.question).toHaveCount(0)
    await expect(footer(page)).toContainText('Coffre déverrouillé')
  })

  test('coffre abîmé : expliqué depuis la barre du bas, sans promettre un geste impossible', async ({ app, page }) => {
    await app.open('vault=damaged')
    await footer(page).getByRole('button', { name: 'Coffre indisponible' }).click()
    await expect(app.question).toContainText('coffre.bin : ce coffre est abîmé')
    await expect(app.question.locator('input')).toHaveCount(0)
    await expect(app.question.getByRole('button')).toHaveCount(1)
    await app.press('Enter')
    await expect(app.question).toHaveCount(0)
    await expect(footer(page).getByRole('button', { name: 'Coffre indisponible' })).toBeFocused()
  })
})
