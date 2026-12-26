// Corps, tableaux, volets et fichiers : ce qui est écrit reste écrit.

import { type App, expect, test } from './page'

const editor = '[data-zone=request] .cm-content'
async function chooseBody(app: App, name: string) {
  await app.page.getByRole('button', { name: /^Type de corps/ }).click()
  await app.page.getByRole('menuitemradio', { name, exact: true }).click()
}

test('un corps retrouvé après un détour, et l’en-tête qui suit le type', async ({ app, page }) => {
  await app.open()
  await page.locator(editor).click()
  await app.press('Control+a')
  await app.type('{"a":1}')
  await chooseBody(app, 'Formulaire')
  await page.getByRole('button', { name: 'Ajouter un champ' }).click()
  await app.type('nom')
  await app.press('Tab')
  await app.type('Zoé')
  await app.press('Control+Enter')
  await app.responseTab('Chronologie').click()
  await expect(page.locator('pre')).toContainText('content-type: application/x-www-form-urlencoded')
  await chooseBody(app, 'Aucun corps')
  await app.requestTab('En-têtes').click()
  await expect(page.getByText('4 sur 5 envoyés')).toBeVisible()
  await app.requestTab('Corps').click()
  await chooseBody(app, 'JSON')
  await expect(page.locator(editor)).toHaveText('{"a":1}')
  await chooseBody(app, 'Formulaire')
  await expect(page.getByLabel('Valeur de nom')).toHaveValue('Zoé')
})

test('JSON invalide : la bonne ligne, le motif, et le seul endroit en cause souligné', async ({ app, page }) => {
  await app.open()
  const line = page.locator(editor).locator('.cm-line', { hasText: '"remise": 12.5,' })
  await line.click()
  await app.press('End', 'Backspace')
  const state = page.getByRole('button', { name: 'JSON invalide, ligne 16 : virgule attendue' })
  await expect(state).toBeVisible()
  await expect(page.locator('.cm-faulty')).toHaveText('5')
  await expect(page.locator('.cm-faulty-number')).toHaveText('16')
  await expect(page.locator(editor)).toHaveAttribute('aria-invalid', 'true')
  await expect(app.said).toContainText('virgule attendue')
  await state.click()
  await app.press('ArrowRight')
  await app.type(',')
  await expect(page.getByText('JSON valide')).toBeVisible()
  await expect(page.locator(editor)).toHaveAttribute('aria-invalid', 'false')
})

test('XML invalide : il se contrôle comme le JSON, et se dit XML', async ({ app, page }) => {
  await app.open()
  await chooseBody(app, 'XML')
  await page.locator(editor).click()
  await app.press('Control+a')
  await app.type('<client><nom>Zoé</client>')
  await expect(page.getByRole('button', { name: /^XML invalide, ligne 1 : balise mal écrite/ })).toBeVisible()
  await app.press('Control+a')
  await app.type('<client>Zoé</client>')
  await expect(page.getByText('XML valide')).toBeVisible()
})

test('recherche dans le corps : une barre d’une ligne, le remplacement à la demande', async ({ app, page }) => {
  await app.open()
  await page.locator(editor).click()
  await app.press('Control+f')
  await app.type('fleurs')
  const bar = page.locator('.cm-panels')
  await expect(bar.getByRole('status')).toHaveText('1 résultat')
  await app.press('Enter')
  await expect(bar.getByRole('status')).toHaveText('1 sur 1')
  expect((await bar.boundingBox())!.height).toBeLessThanOrEqual(39)
  await bar.getByRole('button', { name: 'Remplacer', exact: true }).click()
  await app.type('arbres')
  await bar.getByRole('button', { name: 'Tout remplacer' }).click()
  await expect(page.locator(editor)).toContainText('"arbres"')
  await bar.getByRole('button', { name: 'Respecter la casse' }).click()
  await expect(bar.getByRole('button', { name: 'Respecter la casse' })).toHaveAttribute('aria-pressed', 'true')
  await bar.getByLabel('Rechercher', { exact: true }).focus()
  await app.press('Escape')
  await expect(bar).toHaveCount(0)
  await expect(page.locator(editor)).toBeFocused()
})

test('les paramètres d’une adresse tapée à l’accueil sont dans le tableau, et y restent', async ({ app, page }) => {
  await app.open('scenario=first')
  await app.type('localhost:8080/clients?page=2&par_page=5')
  await app.press('Enter')
  await expect(app.status).toContainText('200')
  await expect(page.getByLabel('Valeur de par_page')).toHaveValue('5')
  await page.getByRole('button', { name: 'Ajouter un paramètre' }).click()
  await app.type('tri')
  await expect(app.address).toHaveValue('localhost:8080/clients?page=2&par_page=5&tri')
})

test('une ligne venue de l’adresse, avant ou après l’envoi, garde le champ où l’on tape', async ({ app, page }) => {
  await app.open()
  await app.press('Control+n')
  await expect(app.address).toBeFocused()
  await app.type('https://a.example/x?page=1&tri=nom')
  await page.getByLabel('Valeur de page').click()
  await app.press('End')
  await app.type('25')
  await expect(app.address).toHaveValue('https://a.example/x?page=125&tri=nom')
  await expect(page.getByLabel('Valeur de page')).toBeFocused()
  await app.press('Control+Enter')
  await expect(app.status).toContainText('200')
  await app.address.click()
  await app.press('End')
  await app.type('&sens=haut')
  await page.getByLabel('Valeur de sens').click()
  await app.press('End')
  await app.type('-bas')
  await expect(app.address).toHaveValue('https://a.example/x?page=125&tri=nom&sens=haut-bas')
  await expect(page.getByLabel('Valeur de sens')).toBeFocused()
})

test('une ligne venue du disque aussi', async ({ app, page }) => {
  await app.open()
  await app.requestTab('En-têtes').click()
  await app.pull({ http: { headers: [{ name: 'Accept', value: 'a' }, ...Array.from({ length: 7 }, (_, i) => ({ name: `X-${i}`, value: '' }))] } })
  await page.getByLabel('Valeur de X-6').click()
  await app.type('xyz')
  await expect(page.getByLabel('Valeur de X-6')).toHaveValue('xyz')
  await expect(page.getByLabel('Valeur de X-6')).toBeFocused()
})

test('retirer ou déplacer une ligne s’annule, sans toucher aux autres champs', async ({ app, page }) => {
  await app.open()
  await app.tab('Lister les clients').click()
  await page.getByLabel('Valeur de par_page').fill('5099')
  await page.getByRole('button', { name: 'Retirer page' }).click()
  await expect(app.address).toHaveValue('{{host}}/clients?par_page=5099')
  await app.press('Control+z')
  await expect(app.address).toHaveValue('{{host}}/clients?page=1&par_page=5099')
  await app.press('Control+z')
  await expect(app.address).toHaveValue('{{host}}/clients?page=1&par_page=50')
  await app.press('Control+Shift+z')
  await expect(app.address).toHaveValue('{{host}}/clients?page=1&par_page=5099')
})

test('déplacer une ligne sans glisser : le menu de la poignée', async ({ app, page }) => {
  await app.open()
  await app.requestTab('En-têtes').click()
  await page.getByRole('row', { name: 'Envoyer Accept', exact: false }).first().hover()
  await page.getByRole('button', { name: 'Déplacer Accept', exact: true }).click()
  await page.getByRole('menuitem', { name: 'Monter' }).click()
  await expect(page.getByLabel('Nom, ligne 1')).toHaveValue('Accept')
  await expect(page.getByRole('button', { name: 'Déplacer Accept', exact: true })).toBeFocused()
})

test('chaque requête retrouve son volet', async ({ app }) => {
  await app.open()
  await expect(app.requestTab('Corps')).toHaveAttribute('aria-selected', 'true')
  await app.press('Control+n')
  await expect(app.requestTab('Paramètres')).toHaveAttribute('aria-selected', 'true')
  await app.press('Control+2')
  await expect(app.requestTab('Corps')).toHaveAttribute('aria-selected', 'true')
})

test('un corps que ce menu ne sait pas créer se retrouve après un détour', async ({ app, page }) => {
  await app.open()
  await app.pull({ http: { body: { type: 'sparql', data: 'SELECT ?a' } } })
  await expect(page.getByRole('heading', { name: 'sparql' })).toBeVisible()
  await chooseBody(app, 'JSON')
  await expect(page.locator(editor)).toBeVisible()
  await chooseBody(app, 'sparql')
  await expect(page.getByRole('heading', { name: 'sparql' })).toBeVisible()
  // Revenu au contenu du fichier : plus rien à enregistrer.
  await app.requestTab('En-têtes').click()
  await expect(page.getByLabel('Nom, ligne 1')).toHaveValue('Accept')
})

test('choisir « Aucun corps » laisse dans le volet Corps', async ({ app, page }) => {
  await app.open()
  await chooseBody(app, 'Aucun corps')
  await expect(page.getByRole('heading', { name: 'Aucun corps envoyé' })).toBeVisible()
  await expect(app.requestTab('Corps')).toHaveAttribute('aria-selected', 'true')
  await expect(page.getByRole('button', { name: /^Type de corps/ })).toBeFocused()
})

test('les champs d’une authentification se retrouvent après un détour par un autre type', async ({ app, page }) => {
  await app.open()
  await app.requestTab('Authentification').click()
  const choose = async (name: string) => {
    await page.getByRole('button', { name: /^Type/ }).click()
    await page.getByRole('menuitemradio', { name }).click()
  }
  await choose('Nom et mot de passe')
  await page.getByLabel('Nom', { exact: true }).fill('marie')
  await page.getByLabel('Mot de passe', { exact: true }).fill('{{jeton}}')
  await choose('Héritée')
  await choose('Jeton Bearer')
  await choose('Nom et mot de passe')
  await expect(page.getByLabel('Nom', { exact: true })).toHaveValue('marie')
  await expect(page.getByLabel('Mot de passe', { exact: true })).toHaveValue('{{jeton}}')
})

test('fermer un onglet après un changement d’environnement : le voisin montre le nouveau serveur', async ({ app, page }) => {
  await app.open()
  for (const name of ['Rembourser', 'Créer un client']) {
    await app.tab(name).click()
    await expect(page.locator('.real')).toContainText('recette')
  }
  await app.environment('Production')
  await app.press('Control+w')
  await expect(app.tab('Rembourser')).toHaveAttribute('aria-selected', 'true')
  await expect(page.locator('.real')).toHaveText('https://api.boutique.example/paiements/P-90412/remboursement')
  await expect(page.getByText('JSON valide')).toBeVisible()
})

test('une requête vide jamais touchée se ferme sans question', async ({ app, page }) => {
  await app.open()
  await app.press('Control+n')
  await expect(app.address).toBeFocused()
  await expect(page.getByRole('contentinfo')).not.toContainText('non enregistrée')
  await app.press('Control+w')
  await expect(app.tab('Sans titre')).toHaveCount(0)
})

test('un fichier mal typé s’explique et s’ouvre en texte, les autres onglets continuent', async ({ app, page }) => {
  await app.open('scenario=misshapen')
  await expect(page.getByRole('heading', { name: '« Créer un client » ne se lit pas' })).toBeVisible()
  await expect(page.getByText('/http/headers')).toBeVisible()
  await app.press('Control+Enter')
  await expect(page.getByRole('contentinfo')).toContainText('Revenez au formulaire')
  await app.press('Control+1')
  await expect(app.address).toHaveValue('{{host}}/clients?page=1&par_page=50')
  await app.press('Control+2')
  await page.getByRole('button', { name: 'Ouvrir le texte' }).click()
  await expect(page.locator(editor)).toContainText('headers: oops')
})

test('une erreur d’affichage ne vide pas la fenêtre', async ({ app, page }) => {
  app.expected = /ListFormat/
  await page.addInitScript(() => {
    Object.defineProperty(Intl, 'ListFormat', { value: null })
  })
  await app.open('scenario=missing')
  await app.press('Control+Enter')
  await expect(page.getByRole('heading', { name: '« Créer un client » ne s’affiche pas' })).toBeVisible()
  await app.press('Control+3')
  await expect(app.address).toHaveValue('{{host}}/paiements/P-90412/remboursement')
})

test('trouver une route par son adresse, dans l’arbre et partout', async ({ app, page }) => {
  await app.open()
  await page.locator('#filter').fill('4182')
  await expect(app.row('Modifier un client')).toContainText('…ts/4182')
  await expect(app.row('Lister les clients')).toHaveCount(0)
  await app.press('Control+k')
  await app.type('4182 supprimer')
  await expect(page.getByRole('option')).toHaveCount(1)
  await app.press('Enter')
  await expect(app.tab('Supprimer un client')).toBeVisible()
})

test('renommer avec le nom d’une voisine garde les deux', async ({ app }) => {
  await app.open()
  await app.row('Lister les clients').focus()
  await app.press('F2')
  await app.type('Créer un client')
  await app.press('Enter')
  await expect(app.row('Créer un client')).toHaveCount(2)
})

test('la corbeille : deux boutons, et une case pour les secrets', async ({ app }) => {
  await app.open()
  await app.row('Supprimer un client').focus()
  await app.press('Delete')
  await expect(app.question.getByRole('button')).toHaveCount(2)
  await app.question.getByLabel('Oublier aussi ses secrets de ce poste').check()
  await app.question.getByRole('button', { name: 'Mettre à la corbeille' }).click()
  await expect(app.row('Supprimer un client')).toHaveCount(0)
})

test('comparaison : relue quand le disque change encore, et entière au clavier', async ({ app, page }) => {
  await app.open('scenario=conflict&again=1500')
  await app.address.fill('{{host}}/mienne')
  await page.getByRole('button', { name: 'Comparer' }).click()
  await expect(page.locator('.cm-collapsedLines').first()).toBeVisible()
  await expect(page.locator('.cm-merge-a')).toContainText('/v2/clients')
  await expect(page.locator('.cm-merge-a')).toContainText('/v3/encore')
  // De notre côté aussi, une fois la frappe confiée.
  await app.address.fill('{{host}}/mienne/2')
  await expect(page.locator('.cm-merge-b')).toContainText('/mienne/2')
  await page.getByRole('button', { name: 'Montrer tout le fichier' }).focus()
  await app.press('Enter')
  await expect(page.locator('.cm-collapsedLines')).toHaveCount(0)
  await expect(page.locator('.cm-merge-a')).toContainText('auth: inherit')
})

test('comparaison : relue pendant la lecture, elle garde le côté, le curseur et le défilement', async ({ app, page }) => {
  await page.setViewportSize({ width: 1100, height: 400 })
  await app.open('scenario=conflict')
  await app.address.fill('{{host}}/mienne')
  await page.getByRole('button', { name: 'Comparer' }).click()
  await page.getByRole('button', { name: 'Montrer tout le fichier' }).click()
  const mine = page.locator('.cm-merge-b .cm-content')
  await mine.focus()
  await app.press('Control+End')
  const view = page.locator('.merge')
  await expect.poll(() => view.evaluate((pane) => pane.scrollTop)).toBeGreaterThan(100)
  const before = await view.evaluate((pane) => pane.scrollTop)
  // Dernière ligne du fichier : seules celles que l'on voit sont dans la page.
  await app.pull({ http: { auth: 'none' } })
  await expect(page.locator('.cm-merge-a')).toContainText('auth: none')
  await expect(mine).toBeFocused()
  expect(Math.abs((await view.evaluate((pane) => pane.scrollTop)) - before)).toBeLessThan(60)
  // La sélection aussi : remonter d'une ligne ne ramène pas en haut.
  await app.press('ArrowUp')
  expect(await view.evaluate((pane) => pane.scrollTop)).toBeGreaterThan(100)
})

test('derrière une question, les raccourcis attendent', async ({ app, page }) => {
  await app.open()
  await app.address.fill('{{host}}/x')
  await app.press('Control+w')
  await app.question.waitFor()
  await app.press('Control+n', 'Control+k', 'Control+e', 'Control+1')
  await expect(app.question).toHaveCount(1)
  await expect(app.tab('Sans titre')).toHaveCount(0)
  await expect(app.tab('Créer un client')).toHaveAttribute('aria-selected', 'true')
  await expect(page.getByRole('menu')).toHaveCount(0)
})

test('le menu d’environnement montre le serveur visé', async ({ app, page }) => {
  await app.open()
  await app.press('Control+e')
  await expect(page.getByRole('menuitemradio', { name: 'Production' })).toContainText('api.boutique.example')
  await expect(page.getByRole('menuitemradio', { name: 'Production' })).toContainText('protégé')
  await expect(page.getByRole('menuitemradio', { name: 'Local' })).toContainText('localhost:8080')
})

test('un nom d’environnement long se coupe avec des points, partout, et la flèche reste', async ({ app, page }) => {
  const long = 'Préproduction Europe de l’Ouest, grappe n° 2 (équipe Paiements)'
  await page.route('**/assets/fake-*.js', async (route) => {
    const response = await route.fetch()
    await route.fulfill({ response, body: (await response.text()).replaceAll('Recette', long) })
  })
  await app.open()
  const button = page.locator('#environment')
  await expect(button).toHaveAttribute('data-tip', new RegExp(`^${long.slice(0, 20)}`))
  expect((await button.boundingBox())!.width).toBeLessThanOrEqual(221)
  const arrow = (await button.locator('svg').last().boundingBox())!
  const box = (await button.boundingBox())!
  expect(arrow.x + arrow.width).toBeLessThanOrEqual(box.x + box.width)
  const isCut = (selector: string) => page.locator(selector).first().evaluate((element) => element.scrollWidth > element.clientWidth && getComputedStyle(element).textOverflow === 'ellipsis')
  expect(await isCut('#environment .names')).toBe(true)
  expect(await isCut('footer .environment .cut')).toBe(true)
  await app.press('Control+e')
  const menu = (await page.getByRole('menu').boundingBox())!
  const hint = (await page.getByRole('menuitemradio', { name: long.slice(0, 20) }).locator('.hint').boundingBox())!
  expect(hint.x + hint.width).toBeLessThanOrEqual(menu.x + menu.width)
})
