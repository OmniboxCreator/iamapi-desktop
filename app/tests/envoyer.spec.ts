import { expect, test } from './page'

test('première ouverture : une adresse et Entrée', async ({ app, page }) => {
  await app.open('scenario=first')
  await app.type('localhost:8080/sante')
  await expect(page.locator('.preview .host')).toHaveText('localhost:8080')
  await app.press('Enter')
  await expect(app.status).toContainText('200')
  await expect(app.tab('Sans titre')).toBeVisible()
})

test('première ouverture : l’adresse tapée avant que la requête existe se retrouve dans l’aperçu', async ({ app, page }) => {
  await app.open('scenario=first&delay=docNew:400')
  await app.type('localhost:8080/sante')
  await expect(page.locator('.preview .host')).toHaveText('localhost:8080')
})

test('première ouverture : l’aperçu a toute sa place dès le début, rien ne bouge en tapant', async ({ app, page }) => {
  await app.open('scenario=first')
  const below = page.locator('.duo')
  const start = await below.boundingBox()
  await expect(page.locator('.preview')).toContainText('user-agent: IamApi/0.1')
  await expect(page.locator('.preview')).toContainText('accept:')
  expect(await below.boundingBox()).toEqual(start)
  await app.type('l')
  await expect(page.locator('.preview .host')).toHaveText('l')
  expect(await below.boundingBox()).toEqual(start)
})

test('première ouverture : Ctrl+K cherche déjà une action, comme la page l’annonce', async ({ app, page }) => {
  await app.open('scenario=first')
  await expect(page.locator('.duo li')).toHaveCount(7)
  await app.press('Control+k')
  await app.type('theme clair')
  await app.press('Enter')
  await expect(page.locator('html')).toHaveAttribute('data-theme', 'light')
})

test('au clavier seul : trouver, corriger, envoyer, enregistrer, fermer', async ({ app, page }) => {
  await app.open()
  // « / » seul n'agit que dans l'arbre.
  await app.press('F6', '/')
  await app.type('modifier')
  await app.press('Enter')
  await expect(app.tab('Modifier un client')).toHaveAttribute('aria-selected', 'true')
  await app.press('F6')
  await expect(app.address).toBeFocused()
  await app.press('End')
  await app.type('?rang=1')
  await app.press('Control+Enter')
  await expect(app.status).toContainText('200')
  // La toute dernière frappe est bien partie.
  await expect(page.getByRole('region', { name: 'Derniers envois' })).toContainText('/clients/4182')
  await app.press('F6', 'ArrowRight', 'F6', 'ArrowRight', 'ArrowRight')
  await expect(app.responseTab('Chronologie')).toBeFocused()
  await expect(page.locator('pre')).toContainText('PUT /clients/4182?rang=1 HTTP/2')
  await app.press('Control+s')
  await expect(app.tab(/Modifier un client$/)).toBeVisible()
  await app.press('Control+w')
  await expect(app.tab('Modifier un client')).toHaveCount(0)
})

test('l’envoi emporte la frappe qui le précède', async ({ app }) => {
  await app.open()
  await app.address.fill('{{host}}/clients/essai')
  await app.press('Control+Enter')
  await expect(app.status).toContainText('200')
  await app.responseTab('Chronologie').click()
  await expect(app.page.locator('pre')).toContainText('POST /clients/essai')
})

test('deux requêtes partent en même temps, chacune garde sa réponse', async ({ app }) => {
  await app.open('speed=0.15')
  await app.press('Control+Enter')
  await app.press('Control+1')
  await expect(app.tab('Lister les clients')).toHaveAttribute('aria-selected', 'true')
  await app.press('Control+Enter')
  await expect(app.status).toContainText('200')
  await app.press('Control+2')
  await expect(app.status).toContainText('201')
})

test('Échap annule un envoi en cours, et le dit', async ({ app, page }) => {
  await app.open('scenario=slow')
  await app.press('Control+Enter')
  await expect(page.getByRole('heading', { name: 'En attente de recette.boutique.example' })).toBeVisible()
  await expect(page.getByText('Attente du serveur')).toBeVisible()
  await app.press('Escape')
  await expect(app.status).toContainText('Envoi annulé')
  await expect(page.getByText('Le serveur a peut-être déjà reçu la requête')).toBeVisible()
})

test('annulé avant de partir : l’interface dit que rien n’est parti, réponse à l’écran ou non', async ({ app, page }) => {
  await app.open('delay=docDraft:600')
  const response = page.locator('[data-zone=response]')
  for (const url of ['{{host}}/a', '{{host}}/b']) {
    await app.address.fill(url)
    await app.press('Control+Enter')
    await expect(page.locator('[data-zone=address] .send')).toHaveText(/Annuler/)
    await app.press('Escape')
    await expect(response).toContainText('Rien n’est parti')
    await expect(response).not.toContainText('peut-être déjà reçu')
    await app.press('Control+Enter')
    await expect(app.status).toContainText('200')
  }
})

test('production : la question protège, Entrée renonce, lire ne demande rien', async ({ app }) => {
  await app.open()
  await app.environment('Production')
  await app.press('Control+Enter')
  await expect(app.question).toContainText('https://api.boutique.example/clients')
  await app.press('Control+Enter')
  await expect(app.question).toBeVisible()
  await app.press('Enter')
  await expect(app.question).toHaveCount(0)
  await expect(app.status).toHaveCount(0)
  await app.press('Control+Enter', 'Tab', 'Enter')
  await expect(app.status).toContainText('201')
  await app.tab('Lister les clients').click()
  await app.press('Control+Enter')
  await expect(app.status).toContainText('200')
})

test('une réponse d’un autre environnement le dit', async ({ app, page }) => {
  await app.open()
  await app.press('Control+Enter')
  await expect(app.status).toContainText('201')
  await app.environment('Local')
  await expect(page.locator('[data-zone=response]')).toContainText('reçue de Recette')
  await expect(page.locator('.real')).toHaveText('http://localhost:8080/clients')
})

test('variable manquante : la saisir sur place, puis envoyer', async ({ app, page }) => {
  await app.open('scenario=missing')
  await app.press('Control+Enter')
  await expect(page.getByRole('heading', { name: '{{jeton}} n’a pas de valeur dans Recette' })).toBeVisible()
  await expect(page.getByText('une valeur dans Local et Production')).toBeVisible()
  await expect(page.getByText('Utilisée dans : Authentification')).toBeVisible()
  await expect(page.getByLabel('Valeur pour Recette')).toBeFocused()
  await app.type('secret-saisi')
  await app.press('Enter')
  await expect(app.status).toContainText('201')
  expect(await page.content()).not.toContain('secret-saisi')
})

test('variable manquante : un refus du coffre se dit, et Ctrl+Entrée range aussi la valeur', async ({ app, page }) => {
  await app.open('scenario=missing&fail=variableSave:secrets.keyring:1')
  await app.press('Control+Enter')
  await expect(page.getByLabel('Valeur pour Recette')).toBeFocused()
  await app.type('secret-saisi')
  await app.press('Enter')
  await expect(page.locator('[data-zone=response]').getByRole('alert')).not.toBeEmpty()
  await expect(page.getByLabel('Valeur pour Recette')).toHaveValue('secret-saisi')
  await app.press('Control+Enter')
  await expect(app.status).toContainText('201')
})

test('passer en http:// : jamais devant une variable qui porte le schéma', async ({ app, page }) => {
  await app.open('fail=requestSend:net.tls_absent')
  await app.press('Control+Enter')
  await expect(page.getByText('Le début de l’adresse vient de {{host}}, environnement Recette')).toBeVisible()
  await page.getByRole('button', { name: 'Voir les variables' }).click()
  await expect(app.requestTab('Variables')).toHaveAttribute('aria-selected', 'true')
  await app.address.fill('https://a.example/x')
  await app.press('Control+Enter')
  await page.getByRole('button', { name: 'Envoyer en http://' }).click()
  await expect(app.address).toHaveValue('http://a.example/x')
})

test('certificat expiré : rien n’est parti, un seul envoi sans contrôle', async ({ app, page }) => {
  await app.open('scenario=certificate')
  await app.press('Control+Enter')
  await expect(app.status).toHaveText('Certificat expiré')
  await expect(page.getByText('ni vos en-têtes ni le corps n’ont quitté ce poste')).toBeVisible()
  await page.getByRole('button', { name: 'Envoyer sans vérifier' }).click()
  await expect(app.status).toContainText('201')
  await expect(page.locator('main').getByText('Certificat non vérifié.')).toBeVisible()
  await app.press('Control+Enter')
  await expect(app.status).toHaveText('Certificat expiré')
})

test('erreur réseau : le port refusé est nommé, et on peut renvoyer', async ({ app, page }) => {
  await app.open('scenario=network')
  await app.press('Control+Enter')
  await expect(page.locator('[data-zone=response] h2')).toContainText('443')
  await expect(page.getByRole('button', { name: 'Renvoyer' })).toBeVisible()
})

test('coller une commande curl ouvre un onglet sans toucher à la requête affichée', async ({ app, page }) => {
  await app.open()
  await page.evaluate(() => navigator.clipboard.writeText("curl -X PUT -H 'X-Essai: 1' https://a.example/chemin"))
  await app.address.click()
  await app.press('Control+v')
  await expect(app.address).toHaveValue('https://a.example/chemin')
  await app.tab('Créer un client').click()
  await expect(app.address).toHaveValue('{{host}}/clients')
})

test('une adresse inutilisable le dit sous le champ, avant l’envoi', async ({ app, page }) => {
  await app.open()
  await app.address.fill('https://')
  await expect(app.address).toHaveAttribute('aria-invalid', 'true')
  await expect(page.locator('#address-failure')).not.toBeEmpty()
  await app.address.fill('https://a.example')
  await expect(page.locator('#address-failure')).toHaveCount(0)
})
