// Où va le focus quand ce qui le portait disparaît. La page commune refuse déjà qu'il tombe sur le document ; ici, on
// vérifie qu'il arrive à un endroit utile.

import { expect, test } from './page'

test('envoyer et annuler : le même bouton garde le focus', async ({ app, page }) => {
  await app.open('scenario=slow')
  const send = page.locator('[data-zone=address] .send')
  await send.focus()
  await app.press('Enter')
  await expect(send).toHaveText(/Annuler/)
  await expect(send).toBeFocused()
  await app.press('Enter')
  await expect(app.status).toContainText('Envoi annulé')
  await expect(send).toBeFocused()
})

test('F6 mène à l’onglet choisi du volet, et Entrée n’en change pas', async ({ app, page }) => {
  await app.open()
  await app.requestTab('Variables').click()
  await app.address.click()
  await app.press('F6')
  await expect(app.requestTab('Variables')).toBeFocused()
  await app.press('Enter')
  await expect(app.requestTab('Variables')).toHaveAttribute('aria-selected', 'true')
  // Même endroit quand un bouton disparaît sous le focus.
  await page.getByRole('row', { name: 'jeton' }).getByRole('button', { name: 'Oublier la valeur' }).click()
  await app.press('Tab', 'Enter')
  await expect(app.requestTab('Variables')).toBeFocused()
})

test('un double clic sur Envoyer n’annule pas l’envoi', async ({ app, page }) => {
  await app.open()
  await page.locator('[data-zone=address] .send').dblclick()
  await expect(app.status).toContainText('201')
})

test('fermer des onglets à la suite, au clavier, jusqu’au dernier', async ({ app, page }) => {
  await app.open()
  await app.tab('Créer un client').focus()
  await app.press('Delete')
  await expect(app.tab('Rembourser')).toBeFocused()
  await app.press('Delete')
  await expect(app.tab('Lister les clients')).toBeFocused()
  await app.press('Control+w')
  await expect(page.locator('[data-zone=home] button').first()).toBeFocused()
})

test('la croix d’un onglet, « Ne pas enregistrer »', async ({ app, page }) => {
  await app.open()
  await app.address.fill('{{host}}/x')
  await app.tab('Créer un client').focus()
  await app.press('Delete')
  await app.question.getByRole('button', { name: 'Ne pas enregistrer' }).click()
  await expect(app.tab('Rembourser')).toBeFocused()
  await page.getByTitle('Fermer l’onglet').nth(1).click()
  await expect(app.tab('Lister les clients')).toBeFocused()
})

test('arbre : renommer, déplacer, mettre à la corbeille', async ({ app }) => {
  await app.open()
  await app.row('Lister les clients').focus()
  await app.press('F2')
  await app.type('Tous')
  await app.press('Enter')
  await expect(app.row('Tous')).toBeFocused()
  await app.press('Alt+ArrowDown')
  await expect(app.row('Tous')).toHaveAttribute('aria-posinset', '2')
  await expect(app.row('Tous')).toBeFocused()
  await app.press('Delete')
  await app.question.waitFor()
  await app.press('Tab', 'Enter')
  await expect(app.row('Tous')).toHaveCount(0)
  await expect(app.row('Modifier un client')).toBeFocused()
  await app.press('ArrowUp')
  await expect(app.row('Créer un client')).toBeFocused()
})

test('la recherche de la réponse rend la main au texte', async ({ app, page }) => {
  await app.open()
  await app.press('Control+Enter')
  await expect(app.status).toContainText('201')
  const text = page.locator('[data-zone=response] .cm-content')
  await text.locator('.cm-line').first().waitFor()
  await app.press('Control+f', 'Escape')
  await expect(text).toBeFocused()
  await app.press('Control+f')
  await page.locator('[data-zone=response]').getByRole('button', { name: 'Fermer' }).click()
  await expect(text).toBeFocused()
})

test('renvoyer depuis un onglet de la réponse y revient', async ({ app }) => {
  await app.open('speed=0.05')
  await app.press('Control+Enter')
  await expect(app.status).toContainText('201')
  await app.responseTab('Chronologie').click()
  await app.press('Control+Enter')
  await expect(app.page.getByRole('heading', { name: 'En attente' })).toBeVisible()
  await expect(app.status).toContainText('201')
  await expect(app.responseTab('Chronologie')).toBeFocused()
})

test('conflit : garder, prendre, et un enregistrement refusé mène au choix', async ({ app, page }) => {
  for (const choice of ['Garder ma version', 'Prendre celle du disque']) {
    await app.open('scenario=conflict')
    await app.address.fill('{{host}}/x')
    await expect(page.getByRole('button', { name: choice })).toBeVisible()
    await app.press('Control+s')
    await expect(page.getByRole('button', { name: 'Comparer' })).toBeFocused()
    await expect(page.getByRole('contentinfo')).toContainText('Non enregistrée : choisissez d’abord une version')
    await page.getByRole('button', { name: choice }).click()
    await expect(app.address).toBeFocused()
  }
})

test('secret : remplacer, renoncer, valider ; tableau vidé', async ({ app, page }) => {
  await app.open()
  await app.requestTab('Variables').click()
  const replace = page.getByRole('row', { name: 'jeton' }).getByRole('button', { name: 'Remplacer la valeur' })
  await replace.click()
  await app.press('Escape')
  await expect(replace).toBeFocused()
  await app.press('Enter')
  await app.type('x')
  await app.press('Enter')
  await expect(replace).toBeFocused()
  await page.getByRole('button', { name: 'Ajouter une variable' }).click()
  await app.type('a')
  await page.getByRole('button', { name: 'Retirer a' }).click()
  await expect(page.getByRole('button', { name: 'Ajouter une variable' })).toBeFocused()
  await app.press('Control+z')
  await expect(page.getByLabel('Nom, ligne 1')).toHaveValue('a')
})

test('certificat, variable manquante, production : la suite du geste garde une place', async ({ app, page }) => {
  await app.open('scenario=certificate')
  await app.press('Control+Enter')
  await page.getByRole('button', { name: 'Envoyer sans vérifier' }).click()
  await expect(app.status).toContainText('201')
  await expect(app.responseTab('Corps')).toBeFocused()
  await app.environment('Production')
  await page.getByRole('button', { name: 'Revenir à Recette' }).click()
  await expect(app.address).toBeFocused()
})

test('première requête : l’accueil laisse sa place à l’adresse', async ({ app }) => {
  await app.open('scenario=first')
  await app.type('localhost:8080/sante')
  await app.press('Enter')
  await expect(app.status).toContainText('200')
  await expect(app.address).toBeFocused()
})

test('sortir d’un éditeur avec Échap puis Tab n’annule pas l’envoi en cours', async ({ app, page }) => {
  await app.open('scenario=slow')
  const editor = page.locator('[data-zone=request] .cm-content')
  await editor.click()
  await expect(page.getByRole('contentinfo')).toContainText('Sortir de l’éditeur')
  await app.press('Control+Enter', 'Escape', 'Tab')
  await expect(page.getByRole('separator', { name: 'Taille de la réponse' })).toBeFocused()
  await expect(app.status).toContainText('En cours')
  await app.press('Escape')
  await expect(app.status).toContainText('Envoi annulé')
})
