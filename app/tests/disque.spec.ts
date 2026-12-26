// Fichier changé ailleurs sans brouillon : il est relu en silence, et tout l'écran le suit.

import { expect, test } from './page'

const moved = { method: 'DELETE', url: '{{host}}/clients/4182' }

test('fichier relu : l’adresse réelle, la faute du corps et les variables sont celles du nouveau', async ({ app, page }) => {
  await app.open()
  await expect(page.getByText('JSON valide')).toBeVisible()
  await app.pull({ http: { ...moved, body: { type: 'json', data: '{"a": }' } }, runtime: { variables: [{ name: 'magasin', value: 'lyon-02' }] } })
  await expect(page.locator('.real')).toHaveText('https://recette.boutique.example/clients/4182')
  await expect(page.getByText('JSON valide')).toHaveCount(0)
  await expect(page.getByRole('button', { name: /^JSON invalide, ligne 1/ })).toBeVisible()
  await app.requestTab('Variables').click()
  await expect(page.getByRole('table', { name: 'Toutes les variables visibles' }).getByRole('row', { name: 'magasin' })).toContainText('lyon-02')
})

test('fichier relu, en production : la question cite ce qui partira, et l’envoi passe', async ({ app, page }) => {
  await app.open()
  await app.environment('Production')
  await expect(page.locator('.real')).toHaveText('https://api.boutique.example/clients')
  await app.pull({ http: moved })
  await expect(app.address).toHaveValue(moved.url)
  await app.press('Control+Enter')
  await expect(app.question).toContainText('DELETE https://api.boutique.example/clients/4182')
  await app.press('Tab', 'Enter')
  await expect(app.status).toContainText('204')
})

test('conflit, puis le fichier disparaît : prendre celle du disque est refusé, et le brouillon devient tout ce qui reste', async ({ app, page }) => {
  await app.open()
  await app.address.fill('{{host}}/brouillon')
  await app.pull({ http: moved })
  await expect(page.getByRole('button', { name: 'Prendre celle du disque' })).toBeVisible()
  // Rien ne l'annonce encore : c'est le geste qui le découvre.
  await page.evaluate(() => void dispatchEvent(new CustomEvent('fake-lose', { detail: { path: 'Clients/Créer un client.yml' } })))
  await page.getByRole('button', { name: 'Prendre celle du disque' }).click()
  await expect(page.getByText(/^Ce fichier a disparu/)).toBeVisible()
  await expect(app.address).toHaveValue('{{host}}/brouillon')
  await expect(page.getByRole('button', { name: 'Prendre celle du disque' })).toHaveCount(0)
})

test('le volet reste celui que l’on regardait, même si le corps a disparu du fichier', async ({ app, page }) => {
  await app.open()
  await page.getByRole('button', { name: /^Type de corps/ }).focus()
  await app.pull({ http: { body: { type: 'none' } } })
  await expect(page.getByRole('heading', { name: 'Aucun corps envoyé' })).toBeVisible()
  await expect(app.requestTab('Corps')).toHaveAttribute('aria-selected', 'true')
})
