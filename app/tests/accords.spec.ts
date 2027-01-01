// Fichiers joints, jeton OAuth 2.0 et proxy de la collection : ce que l'on accepte se lit en entier, un refus mène à son
// champ, et le focus reste à sa place.

import type { Locator, Page } from '@playwright/test'
import { type App, expect, test } from './page'

const footer = (page: Page) => page.getByRole('contentinfo').first()
const token = (page: Page) => page.locator('.token')
async function pick(page: Page, menu: RegExp, name: string) {
  await page.getByRole('button', { name: menu }).click()
  await page.getByRole('menuitemradio', { name, exact: true }).click()
}
/** Rien n'est coupé, ni par l'élément ni par la fenêtre. */
const isWhole = (target: Locator) =>
  target.evaluate((element) => {
    const { left, right } = element.getBoundingClientRect()
    return left >= 0 && right <= innerWidth && [element, ...element.querySelectorAll('*')].every((part) => part.scrollWidth <= part.clientWidth + 1 || getComputedStyle(part).overflow === 'visible')
  })

test.describe('proxy de la collection', () => {
  const LONG = 'proxy.entreprise.example.sous-domaine-tres-long.sous-domaine-tres-long.sous-domaine-tres-long.mechant.example:3128'
  for (const [width, height] of [[1440, 900], [1100, 700], [720, 450]] as const)
    test(`${width}x${height} : l’adresse à accepter se lit jusqu’au bout, au-dessus de son bouton`, async ({ app, page }) => {
      await page.setViewportSize({ width, height })
      await app.open(`proxy=${LONG}`)
      const row = page.locator('.consent')
      await expect(row).toContainText(LONG)
      expect(await isWhole(row)).toBe(true)
      expect(await app.isReachable(row.getByRole('button', { name: 'Accepter ce proxy' }))).toBe(true)
      await expect(row.getByRole('button', { name: 'Accepter ce proxy' })).toHaveAccessibleDescription(new RegExp(LONG.replaceAll('.', '\\.')))
    })

  test('un nom qui imite se montre tel qu’il sera joint ; un nom qui ne se lit pas n’est pas proposé', async ({ app, page }) => {
    await app.open('proxy=proxy.entrepr\u0456se.example:3128')
    await expect(page.locator('.consent')).toContainText('proxy.xn--entreprse-19h.example:3128')
    await expect(page.locator('.consent')).not.toContainText('\u0456')
    await app.open('proxy=\u202Eelpmaxe.tnahcem:3128')
    await expect(page.locator('.echo')).toContainText('Proxy de la collection')
    await expect(page.getByRole('button', { name: 'Accepter ce proxy' })).toHaveCount(0)
    await app.press('Control+Enter')
    await expect(app.status).toContainText('Non envoyée')
    await expect(page.getByRole('button', { name: 'Autoriser et envoyer' })).toHaveCount(0)
  })
})

test.describe('retirer un accord, depuis les réglages de la collection', () => {
  const rows = (page: Page) => page.getByRole('list', { name: 'Serveurs autorisés' }).getByRole('listitem')
  async function agreements(app: App, page: Page) {
    await app.row('Boutique').first().focus()
    await app.press('Alt+Enter')
    await page.getByRole('tablist', { name: 'Réglages transmis' }).getByRole('tab', { name: 'Réglages' }).click()
    await page.getByRole('button', { name: 'Afficher les autorisations' }).click()
  }

  test('le proxy de la collection : l’adresse le propose de nouveau, et rien ne part', async ({ app, page }) => {
    await app.open('proxy=proxy.interne.example:3128')
    await page.getByRole('button', { name: 'Accepter ce proxy' }).click()
    await expect(page.getByRole('button', { name: 'Accepter ce proxy' })).toHaveCount(0)
    await agreements(app, page)
    await expect(rows(page).first()).toContainText('Proxy de la collection')
    await rows(page).getByRole('button', { name: 'Retirer l’accord pour Proxy de la collection sur proxy.interne.example:3128' }).click()
    await expect(rows(page).filter({ hasText: 'Proxy' })).toHaveCount(0)
    await expect(footer(page)).toContainText('Accord retiré')
    await app.tab('Créer un client').click()
    await expect(page.getByRole('button', { name: 'Accepter ce proxy' })).toBeVisible()
    await app.press('Control+Enter')
    await expect(app.status).toContainText('Non envoyée')
  })

  test('un certificat non contrôlé : nommé par sa requête, puis contrôlé de nouveau', async ({ app, page }) => {
    await app.open()
    await app.requestTab('Réglages').click()
    await page.getByRole('button', { name: 'Non contrôlé' }).click()
    await expect(page.getByRole('button', { name: /Certificat non contrôlé/ })).toBeVisible()
    await agreements(app, page)
    await rows(page).getByRole('button', { name: /^Retirer l’accord pour Certificat non contrôlé, requête Clients\/Créer un client sur / }).click()
    await expect(rows(page).filter({ hasText: 'Certificat' })).toHaveCount(0)
    await app.tab('Créer un client').click()
    await expect(page.getByRole('button', { name: 'Contrôlé', exact: true })).toHaveAttribute('aria-pressed', 'true')
    await expect(page.getByRole('button', { name: /Certificat non contrôlé/ })).toHaveCount(0)
  })

  test('coffre fermé : la phrase se demande, puis la liste vient', async ({ app, page }) => {
    await app.open('vault=locked')
    await agreements(app, page)
    await app.question.getByLabel('Phrase de passe').fill('cheval agrafe batterie')
    await app.press('Enter')
    await expect(rows(page)).toHaveCount(4)
  })
})

test.describe('adresse réelle', () => {
  test.use({ viewport: { width: 1100, height: 700 } })

  test('une erreur dite ailleurs y renvoie sans écraser l’adresse', async ({ app, page }) => {
    await app.open('scenario=files')
    await page.getByLabel('Fichier 1 de photo', { exact: true }).fill('/home/moi/Images/enseigne.png')
    await expect(page.locator('.trouble')).toContainText('hors du dossier')
    expect((await page.locator('.real').boundingBox())!.width).toBeGreaterThan(100)
    await app.requestTab('En-têtes').click()
    await page.locator('.echo').getByRole('button', { name: 'Corps' }).click()
    await expect(page.locator('.trouble')).toBeVisible()
  })

  test('une erreur coupée se lit en entier au clavier, dès que l’adresse a le focus, et s’efface en tapant', async ({ app, page }) => {
    await app.open()
    await app.address.fill(`{{host}}/${'tres-long/'.repeat(12)}{{inconnue_au_nom_assez_long_pour_etre_coupe}}/{{et_une_autre_inconnue_encore_plus_longue}}`)
    await expect(page.locator('#address-failure')).toContainText('Sans valeur')
    await app.press('Tab', 'Shift+Tab')
    await expect(app.address).toBeFocused()
    await expect(page.getByRole('tooltip')).toContainText('{{et_une_autre_inconnue_encore_plus_longue}}')
    await app.press('End')
    await app.type('/')
    await expect(page.getByRole('tooltip')).toHaveCount(0)
  })
})

test.describe('fichiers', () => {
  test('choisir un fichier au clavier mène à son chemin', async ({ app, page }) => {
    await app.open('scenario=files')
    await page.getByRole('button', { name: 'Ajouter un champ' }).focus()
    await app.press('Enter')
    await app.type('pieces')
    await page.getByRole('button', { name: 'pieces : champ fichier' }).focus()
    await app.press('Enter')
    await page.getByRole('row', { name: 'pieces' }).getByRole('button', { name: 'Choisir un fichier' }).focus()
    await app.press('Enter')
    await expect(page.getByLabel('Fichier 1 de pieces', { exact: true })).toHaveValue('pieces/photo façade.jpg')
    await expect(page.getByLabel('Fichier 1 de pieces', { exact: true })).toBeFocused()
  })

  test('un fichier relu pendant le dialogue : la ligne d’un collègue n’est jamais écrasée', async ({ app, page }) => {
    const pull = (body: object) => app.pull({ http: { body } })
    await app.open('scenario=files&delay=filesPick:700')
    await page.getByLabel('Fichier 1 de photo', { exact: true }).focus()
    await page.getByRole('button', { name: /Choisir un autre fichier.*photo/ }).click()
    await pull({ type: 'multipart-form', data: ['neuf', 'b', 'cle'].map((name) => ({ name, type: 'text', value: name })) })
    await expect(footer(page)).toContainText('a changé entre-temps')
    await expect(page.getByLabel('Valeur de cle')).toHaveValue('cle')
    await expect(page.getByLabel('Nom, ligne 4')).toHaveCount(0)
    // Seulement déplacée, elle se retrouve.
    await app.open('scenario=files&delay=filesPick:700&pick=/home/moi/projets/boutique/pieces/notice.txt')
    await page.getByLabel('Fichier 1 de photo', { exact: true }).focus()
    await page.getByRole('button', { name: /Choisir un autre fichier.*photo/ }).click()
    await pull({ type: 'multipart-form', data: [{ name: 'photo', type: 'file', value: ['pieces/photo façade.jpg'] }, { name: 'b', type: 'text', value: 'b' }] })
    await expect(page.getByLabel('Fichier 1 de photo', { exact: true })).toHaveValue('pieces/notice.txt')
    await expect(page.getByLabel('Valeur de b')).toHaveValue('b')
  })

  test('autoriser un fichier rend le focus à son chemin, et son refus se dit', async ({ app, page }) => {
    await app.open('scenario=files')
    await page.getByLabel('Fichier 1 de photo', { exact: true }).fill('/home/moi/Images/enseigne.png')
    await expect(app.said).toContainText('hors du dossier')
    await page.getByRole('button', { name: 'Autoriser ce fichier' }).focus()
    await app.press('Enter')
    await expect(page.locator('.trouble')).toHaveCount(0)
    await expect(page.getByLabel('Fichier 1 de photo', { exact: true })).toBeFocused()
  })
})

test.describe('OAuth 2.0', () => {
  test.use({ viewport: { width: 1100, height: 700 } })

  test('un champ vide : la demande refusée y mène, le nomme comme à l’écran, et la boîte du jeton le dit', async ({ app, page }) => {
    await app.open()
    await app.requestTab('Auth').click()
    await pick(page, /^Type/, 'OAuth 2.0')
    await pick(page, /^Parcours/, 'Code d’autorisation')
    await page.getByLabel('Adresse d’autorisation').fill('https://a.example/autoriser')
    await page.getByLabel('Adresse du jeton').fill('https://a.example/jeton')
    await token(page).getByRole('button', { name: 'Obtenir un jeton' }).focus()
    await app.press('Enter')
    const field = page.getByLabel('Identifiant client')
    await expect(field).toBeFocused()
    await expect(field).toHaveAccessibleDescription(/«\u00a0Identifiant client\u00a0» est vide/)
    expect(await app.isReachable(field)).toBe(true)
    await expect(token(page)).toContainText('Identifiant client')
    await expect(page.locator('#request-panel')).not.toContainText('clientId')
  })

  test('un secret vide aussi : son champ est refusé, et dit pourquoi', async ({ app, page }) => {
    await app.open('scenario=oauth')
    await app.tab('Rembourser').click()
    await app.requestTab('Auth').click()
    await pick(page, /^Parcours/, 'Mot de passe')
    await page.getByLabel('Nom', { exact: true }).fill('lectrice')
    await token(page).getByRole('button', { name: 'Obtenir un jeton' }).click()
    const field = page.getByLabel('Mot de passe', { exact: true })
    await expect(field).toBeFocused()
    await expect(field).toHaveAttribute('aria-invalid', 'true')
    await expect(field).toHaveAccessibleDescription(/«\u00a0Mot de passe\u00a0» est vide/)
  })

  test('l’attente du navigateur se dit, sur une ligne ; un envoi refusé pendant ce temps ne la cache pas', async ({ app, page }) => {
    await app.open('scenario=oauth&browser=never&fail=requestSend:oauth.refused')
    await app.tab('Rembourser').click()
    await app.requestTab('Auth').click()
    await token(page).getByRole('button', { name: 'Obtenir un jeton' }).focus()
    await app.press('Enter')
    await expect(app.said).toHaveText('Donnez votre accord dans votre navigateur')
    const elapsed = page.locator('.elapsed')
    expect((await elapsed.boundingBox())!.height).toBeLessThan(24)
    await app.press('Control+Enter')
    await expect(page.locator('[data-zone=response]')).toContainText('a refusé la demande')
    await expect(token(page)).toContainText('Donnez votre accord dans votre navigateur')
    await expect(token(page).getByRole('button', { name: 'Annuler' })).toBeVisible()
  })

  test('environnement protégé : une demande de jeton se confirme, pour lire aussi, et une seule fois tant qu’il est bon', async ({ app, page }) => {
    await app.open('scenario=oauth')
    await app.environment('Production')
    // La requête affichée écrit elle-même : la question cite les deux.
    await app.press('Control+Enter')
    await expect(app.question).toContainText('POST https://sso.boutique.example/jeton POST https://api.boutique.example/clients', { useInnerText: true })
    await app.press('Enter')
    await app.tab('Lister les clients').click()
    await app.press('Control+Enter')
    await expect(app.question).toContainText('POST https://sso.boutique.example/jeton')
    await expect(app.question).not.toContainText('api.boutique.example')
    await app.press('Enter')
    await expect(app.question).toHaveCount(0)
    await expect(app.status).toHaveCount(0)
    await app.requestTab('Auth').click()
    await token(page).getByRole('button', { name: 'Obtenir un jeton' }).click()
    await expect(app.question).toContainText('a besoin d’un jeton')
    await app.press('Tab', 'Enter')
    await expect(token(page)).toContainText('Valable')
    await app.press('Control+Enter')
    await expect(app.status).toContainText('200')
  })

  test('effacer le jeton laisse le focus sur « Obtenir un jeton »', async ({ app, page }) => {
    await app.open('scenario=oauth')
    await app.requestTab('Auth').click()
    await token(page).getByRole('button', { name: 'Obtenir un jeton' }).click()
    await token(page).getByRole('button', { name: 'Effacer le jeton' }).focus()
    await app.press('Enter')
    await expect(token(page)).toContainText('Aucun jeton')
    await expect(token(page).getByRole('button', { name: 'Obtenir un jeton' })).toBeFocused()
  })

  test('changer de type pendant l’attente du coffre : l’autre type ne reçoit aucun champ étranger', async ({ app, page }) => {
    await app.open('delay=variableSave:600')
    await app.requestTab('Auth').click()
    await pick(page, /^Type/, 'Jeton Bearer')
    await page.getByLabel('Jeton', { exact: true }).fill('mon-jeton')
    await pick(page, /^Type/, 'Nom et mot de passe')
    await expect(footer(page)).toContainText('sous le nom token')
    await app.press('Control+k')
    await app.type('ouvrir le texte')
    await app.press('Enter')
    await page.locator('.cm-content').click()
    await app.press('Control+End')
    await expect(page.locator('.cm-content')).toContainText('type: basic')
    await expect(page.locator('.cm-content')).not.toContainText('{{token}}')
  })
})
