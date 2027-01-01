// Ce qu'une collection ou un environnement écrit de son réseau : certificats client, proxy.

import type { Page } from '@playwright/test'
import { type App, expect, test } from './page'

const footer = (page: Page) => page.getByRole('contentinfo').first()
const response = (page: Page) => page.locator('[data-zone=response]')
async function editCollection(app: App, tab: string) {
  await app.press('Control+k')
  await app.type('modifier la collection boutique')
  await app.press('Enter')
  await app.page.getByRole('tablist', { name: 'Réglages transmis' }).getByRole('tab', { name: tab }).click()
}

test.describe('certificats client d’une collection ou d’un environnement', () => {
  const PICK = 'pick=/home/moi/projets/boutique/certs/client.crt'

  test('ajouter, choisir ses fichiers, mettre la phrase au coffre, enregistrer, retirer', async ({ app, page }) => {
    await app.open(PICK)
    await editCollection(app, 'Réglages')
    await page.getByRole('button', { name: 'Ajouter un certificat client' }).click()
    await expect(page.getByLabel('Serveur')).toBeFocused()
    await app.type('*.interne.example:8443')
    await page.getByRole('button', { name: 'Choisir… : Certificat' }).click()
    await expect(page.getByLabel('Certificat', { exact: true })).toHaveValue('certs/client.crt')
    await page.getByLabel('Clé (vide si dans le même fichier)', { exact: true }).fill('certs/client.key')
    await page.getByLabel('Phrase de passe').fill('sentinelle')
    await app.press('Enter')
    await expect(page.getByLabel('Phrase de passe')).toHaveValue('{{certificate_passphrase}}')
    await app.press('Control+s')
    await expect(footer(page)).toContainText('enregistrées')

    await app.press('Control+k')
    await app.type('ouvrir le texte')
    await app.press('Enter')
    for (const line of ['clientCertificates:', 'certificateFilePath: certs/client.crt', 'privateKeyFilePath: certs/client.key', 'type: pem']) await expect(page.locator('.cm-content')).toContainText(line)
    await page.getByRole('button', { name: 'Revenir au formulaire' }).click()

    await page.getByRole('group', { name: 'Format' }).getByRole('button', { name: 'PFX (PKCS #12)' }).click()
    await expect(page.getByLabel('Clé (vide si dans le même fichier)', { exact: true })).toHaveCount(0)
    await page.getByRole('button', { name: 'Retirer *.interne.example:8443' }).click()
    await expect(page.getByLabel('Serveur')).toHaveCount(0)
    await expect(page.getByRole('button', { name: 'Ajouter un certificat client' })).toBeFocused()
  })

  test('un environnement a les siens, à côté de ses autres réglages', async ({ app, page }) => {
    await app.open(PICK)
    await app.press('Control+k')
    await app.type('modifier environnement recette')
    await app.press('Enter')
    const side = page.getByRole('region', { name: 'Réglages', exact: true })
    await side.getByRole('button', { name: 'Ajouter un certificat client' }).click()
    await app.type('api.example')
    await side.getByRole('button', { name: 'Choisir… : Certificat' }).click()
    await expect(side.getByLabel('Certificat', { exact: true })).toHaveValue('certs/client.crt')
    await app.press('Control+s')
    await expect(footer(page)).toContainText('enregistrées')
  })
})

test.describe('proxy écrit par la collection', () => {
  const echo = (page: Page) => page.locator('[data-zone=address]')

  test('montré avant l’envoi, accepté pour cet hôte et ce port', async ({ app, page }) => {
    await app.open('proxy=proxy.interne.example:3128')
    await expect(echo(page)).toContainText('pas encore accepté : proxy.interne.example:3128')
    await app.press('Control+Enter')
    await expect(page.getByRole('heading', { name: 'Le proxy de la collection, proxy.interne.example:3128, n’a pas encore votre accord.' })).toBeVisible()
    await page.getByRole('button', { name: 'Autoriser et envoyer' }).click()
    await expect(app.status).toContainText('201')
    await expect(echo(page)).toContainText('Passe par le proxy de la collection')
    await expect(page.getByRole('button', { name: 'Accepter ce proxy' })).toHaveCount(0)
  })

  test('se saisit, se coupe et se rend dans les réglages de la collection', async ({ app, page }) => {
    await app.open()
    await editCollection(app, 'Réglages')
    const passing = page.getByRole('group', { name: 'Proxy', exact: true })
    await expect(passing.getByRole('button', { name: 'Celui d’IamApi' })).toHaveAttribute('aria-pressed', 'true')
    await expect(page.getByLabel('Hôte')).toHaveCount(0)
    await passing.getByRole('button', { name: 'Le sien' }).click()

    // Vide, une requête le dit, et mène au champ.
    await app.tab('Créer un client').click()
    await app.press('Control+Enter')
    await expect(app.status).toContainText('Non envoyée')
    await page.getByRole('button', { name: 'Ouvrir la collection' }).click()
    await expect(page.getByLabel('Hôte')).toBeVisible()

    await page.getByLabel('Hôte').fill('proxy.interne.example')
    await page.getByLabel('Port').fill('3128')
    await page.getByLabel('Exceptions').fill('*.interne.example')
    await page.getByLabel('Compte').fill('ntlm:SIEGE\\ada')
    await page.getByLabel('Mot de passe').fill('sentinelle')
    await app.press('Enter')
    await expect(page.getByLabel('Mot de passe')).toHaveValue('{{proxy_password}}')
    await app.press('Control+s')
    await expect(footer(page)).toContainText('enregistrées')

    await app.tab('Créer un client').click()
    await expect(echo(page)).toContainText('pas encore accepté : proxy.interne.example:3128')
    await page.getByRole('button', { name: 'Accepter ce proxy' }).click()
    await app.press('Control+Enter')
    await expect(app.status).toContainText('201')

    await app.tab('Boutique').click()
    await passing.getByRole('button', { name: 'Aucun proxy' }).click()
    await expect(page.getByLabel('Hôte')).toHaveCount(0)
    await app.tab('Créer un client').click()
    await expect(echo(page)).not.toContainText('proxy')
    // Ce qui était saisi attend dans le fichier.
    await app.tab('Boutique').click()
    await passing.getByRole('button', { name: 'Le sien' }).click()
    await expect(page.getByLabel('Hôte')).toHaveValue('proxy.interne.example')
    await expect(page.getByLabel('Port')).toHaveValue('3128')
  })

  test('un compte coupé par le fichier se dit, et se remet', async ({ app, page }) => {
    await app.open('proxy=proxy.interne.example:3128&account=ada')
    await editCollection(app, 'Réglages')
    await expect(page.getByText('Ce compte est coupé dans le fichier')).toBeVisible()
    await page.getByRole('button', { name: 'L’employer' }).click()
    await expect(page.getByText('Ce compte est coupé dans le fichier')).toHaveCount(0)
    await expect(page.getByLabel('Compte')).toHaveValue('ada')
  })

  test('le refuser laisse travailler', async ({ app, page }) => {
    await app.open('proxy=proxy.interne.example:3128&refuse=1')
    await page.getByRole('button', { name: 'Accepter ce proxy' }).click()
    await expect(footer(page)).toContainText('Proxy non accepté')
    await app.environment('Local')
    await app.address.fill('http://localhost:8080/clients')
    // Rien ne passe par lui pour ce poste ; l'envoi, lui, attend toujours l'accord.
    await expect(echo(page)).not.toContainText('Proxy de la collection')
    await expect(page.locator('.real')).toHaveText('http://localhost:8080/clients')
  })

  test('ni avec une adresse masquée, ni tant qu’une variable manque', async ({ app, page }) => {
    await app.open('proxy={{jeton}}:3128')
    await expect(echo(page)).toContainText('•••:3128')
    await expect(page.getByRole('button', { name: 'Accepter ce proxy' })).toHaveCount(0)
    await app.press('Control+Enter')
    await expect(response(page)).toContainText('Écrire l’adresse du proxy en clair')
    await expect(page.getByRole('button', { name: 'Autoriser et envoyer' })).toHaveCount(0)
    await app.open('proxy={{relais}}:3128')
    await expect(echo(page)).toContainText('{{relais}}')
    await expect(page.getByRole('button', { name: 'Accepter ce proxy' })).toHaveCount(0)
    await app.press('Control+Enter')
    await expect(response(page)).toContainText('Utilisée dans : proxy de la collection')
  })

  test('un proxy saisi à la main qui n’a pas servi se dit près du statut', async ({ app, page }) => {
    await app.open('manual=proxy.interne.example')
    await app.environment('Local')
    await app.press('Control+Enter')
    await expect(app.status).toContainText('201')
    await expect(response(page)).toContainText('Proxy des réglages non employé')
  })
})
