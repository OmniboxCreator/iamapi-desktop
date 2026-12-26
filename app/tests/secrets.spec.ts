// Un coffre qui refuse toujours : poste sans trousseau, avant toute phrase de passe. Une valeur tapée ne se perd jamais
// sans un mot, et aucun onglet ne reste bloqué.

import { type App, expect, test } from './page'

const REFUSES = 'fail=variableSave:secrets.no_key'
const footer = (app: App) => app.page.getByRole('contentinfo')
const token = (app: App) => app.page.getByLabel('Jeton', { exact: true })

async function chooseAuth(app: App, name: string) {
  await app.page.getByRole('button', { name: /^Type/ }).click()
  await app.page.getByRole('menuitemradio', { name }).click()
}
async function typeToken(app: App) {
  await app.requestTab('Authentification').click()
  await chooseAuth(app, 'Jeton Bearer')
  await token(app).fill('mon-jeton')
}
async function addAuthorization(app: App) {
  await app.requestTab('En-têtes').click()
  await app.page.getByRole('button', { name: 'Ajouter un en-tête' }).click()
  await app.type('Authorization')
  await app.press('Tab')
  await app.type('Bearer abc')
}

test('en-tête retiré : sa valeur est abandonnée, l’interface le dit, et l’onglet continue', async ({ app, page }) => {
  await app.open(REFUSES)
  await addAuthorization(app)
  await page.getByRole('button', { name: 'Retirer Authorization' }).click()
  await expect(footer(app)).toContainText('valeur abandonnée')
  await app.press('Control+Enter')
  await expect(app.status).toContainText('201')
  await app.address.fill('{{host}}/x')
  await app.press('Control+s')
  await expect(footer(app)).toContainText('« Créer un client » enregistrée')
  await app.press('Control+w')
  await expect(app.tab('Créer un client')).toHaveCount(0)
})

test('type d’authentification changé : même chose, et la collection se ferme', async ({ app, page }) => {
  await app.open(REFUSES)
  await typeToken(app)
  await chooseAuth(app, 'Héritée')
  await expect(footer(app)).toContainText('valeur abandonnée')
  await app.press('Control+Enter')
  await expect(app.status).toContainText('201')
  // Revenir au type ne ressuscite pas la valeur abandonnée.
  await chooseAuth(app, 'Jeton Bearer')
  await expect(token(app)).toHaveValue('')
  await chooseAuth(app, 'Héritée')
  await expect(footer(app)).not.toContainText('non enregistrée')
  await app.row('Boutique').click({ button: 'right' })
  await page.getByRole('menuitem', { name: 'Fermer la collection' }).click()
  await expect(app.row('Boutique')).toHaveCount(0)
})

test('d’un type à un autre : le champ disparu emporte sa valeur, enregistrer et envoyer passent', async ({ app }) => {
  await app.open(REFUSES)
  await typeToken(app)
  await chooseAuth(app, 'Nom et mot de passe')
  await expect(token(app)).toHaveCount(0)
  await expect(footer(app)).toContainText('« Jeton », dans « Créer un client » : valeur abandonnée')
  await app.press('Control+s')
  await expect(footer(app)).toContainText('« Créer un client » enregistrée')
  await app.press('Control+Enter')
  await expect(app.status).toContainText('201')
})

test('d’un parcours OAuth 2.0 à un autre : même chose, et le champ commun aux deux garde la sienne', async ({ app, page }) => {
  const flow = async (name: string) => {
    await page.getByRole('button', { name: /^Parcours/ }).click()
    await page.getByRole('menuitemradio', { name, exact: true }).click()
  }
  await app.open(REFUSES)
  await app.requestTab('Authentification').click()
  await chooseAuth(app, 'OAuth 2.0')
  await flow('Mot de passe')
  await page.getByLabel('Mot de passe', { exact: true }).fill('mon-mot-de-passe')
  const client = page.getByLabel('Secret client', { exact: true })
  await client.fill('mon-secret-client')
  await flow('Identifiants du client')
  await expect(page.getByLabel('Mot de passe', { exact: true })).toHaveCount(0)
  await expect(footer(app)).toContainText('« Mot de passe », dans « Créer un client » : valeur abandonnée')
  await expect(client).toHaveValue('mon-secret-client')
  await app.press('Control+s')
  await expect(footer(app)).toContainText('« Secret client », dans « Créer un client » : la valeur attend dans son champ')
  await client.fill('')
  await app.press('Control+s')
  await expect(footer(app)).toContainText('« Créer un client » enregistrée')
})

test('champ hors de l’écran : chaque geste refusé redit pourquoi', async ({ app }) => {
  await app.open(REFUSES)
  await typeToken(app)
  await app.requestTab('Corps').click()
  for (const key of ['Control+Enter', 'Control+s']) {
    await expect(footer(app)).toContainText('« Jeton », dans « Créer un client » : la valeur attend dans son champ')
    await footer(app).getByRole('button', { name: 'Fermer' }).click()
    await expect(footer(app)).not.toContainText('attend dans son champ')
    await app.press(key)
  }
  await expect(footer(app)).toContainText('attend dans son champ')
  await expect(app.status).toHaveCount(0)
  await app.requestTab('Authentification').click()
  await expect(token(app)).toHaveValue('mon-jeton')
})

test('fermer l’onglet demande ; renoncer garde la valeur, accepter ferme', async ({ app }) => {
  await app.open(REFUSES)
  await typeToken(app)
  await app.press('Control+w')
  await expect(app.question).toContainText('attend dans son champ')
  await app.press('Enter')
  await expect(app.question).toHaveCount(0)
  await expect(token(app)).toHaveValue('mon-jeton')
  await app.press('Control+w')
  await app.question.getByRole('button', { name: 'Fermer sans garder ce secret' }).click()
  // Le type changé est une modification comme une autre.
  await expect(app.question).toContainText('Enregistrer « Créer un client »')
  await app.press('Escape')
  await expect(token(app)).toHaveValue('mon-jeton')
  await app.press('Control+w')
  await app.question.getByRole('button', { name: 'Fermer sans garder ce secret' }).click()
  await app.question.getByRole('button', { name: /^Enregistrer/ }).click()
  await expect(app.tab('Créer un client')).toHaveCount(0)
  await expect(footer(app)).not.toContainText('attend dans son champ')
})

test('un en-tête déplacé retrouve sa valeur après un détour', async ({ app, page }) => {
  await app.open(REFUSES)
  await addAuthorization(app)
  await app.press('Alt+ArrowUp', 'Alt+ArrowUp')
  await expect(page.getByLabel('Nom, ligne 5')).toHaveValue('Authorization')
  await app.requestTab('Corps').click()
  // Un en-tête s'ajoute au-dessus : les rangs changent encore.
  await page.getByRole('button', { name: /^Type de corps/ }).click()
  await page.getByRole('menuitemradio', { name: 'Aucun corps' }).click()
  await app.requestTab('En-têtes').click()
  await expect(page.getByLabel('Valeur de Authorization')).toHaveValue('Bearer abc')
  await page.getByRole('button', { name: 'Retirer Authorization' }).click()
  await app.press('Control+Enter')
  await expect(app.status).toContainText('201')
})

test('champ hors de l’écran, requête changée sur le disque : la valeur retrouve son en-tête dès que le coffre la prend', async ({ app, page }) => {
  await app.open('fail=variableSave:secrets.keyring:1')
  await addAuthorization(app)
  await app.requestTab('Corps').click()
  await expect(footer(app)).toContainText('attend dans son champ')
  await app.pull({ http: { url: '{{host}}/ailleurs' } })
  await page.locator('main').getByText('Ce fichier a été modifié ailleurs').waitFor()
  await app.press('Control+Enter')
  await expect(app.status).toContainText('201')
  await app.requestTab('En-têtes').click()
  await expect(page.getByLabel('Valeur de Authorization')).toHaveValue('{{secret}}')
})

test('variable manquante : changer d’environnement ne laisse pas une valeur sans champ bloquer l’envoi', async ({ app, page }) => {
  await app.open(`scenario=missing&${REFUSES}`)
  await app.press('Control+Enter')
  await expect(page.getByLabel('Valeur pour Recette')).toBeFocused()
  await app.type('secret-saisi')
  await app.press('Enter')
  await expect(page.locator('[data-zone=response]').getByRole('alert')).not.toBeEmpty()
  await app.environment('Local')
  await app.press('Control+Enter')
  await expect(app.status).toContainText('201')
  await expect(footer(app)).toContainText('valeur abandonnée')
})

test('un nouveau jeton refusé garde son onglet temporaire ouvert', async ({ app, page }) => {
  await app.open(REFUSES)
  await app.row('Modifier un client').click()
  await expect(app.tab('Modifier un client')).toHaveAttribute('aria-selected', 'true')
  await app.requestTab('Variables').click()
  await page.getByRole('row', { name: 'jeton' }).getByRole('button', { name: 'Remplacer la valeur' }).click()
  await app.type('nouveau')
  await app.row('Lister les factures').click()
  await expect(app.address).toHaveValue('{{host}}/factures?statut=emise')
  await app.tab('Modifier un client').click()
  await expect(page.getByLabel('Nouvelle valeur de jeton')).toHaveValue('nouveau')
})
