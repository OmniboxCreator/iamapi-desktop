// Contrôles automatiques d'axe-core sur chaque état. Ils ne remplacent pas un essai avec Orca et NVDA.

import { readFileSync } from 'node:fs'
import { createRequire } from 'node:module'
import type axe from 'axe-core'
import { type App, expect, test } from './page'

const source = readFileSync(createRequire(import.meta.url).resolve('axe-core/axe.min.js'), 'utf8')

async function check({ page }: App) {
  // Une couleur à mi-chemin d'une transition n'est pas celle qu'on lira.
  await page.waitForFunction(() => document.getAnimations().every((animation) => !(animation instanceof CSSTransition)))
  // `evaluate` passe par le protocole du navigateur : la CSP de la page reste entière.
  await page.evaluate(source)
  const found = await page.evaluate(async () => {
    const { violations } = await (globalThis as unknown as { axe: typeof axe }).axe.run(document, {
      runOnly: ['wcag2a', 'wcag2aa', 'wcag21a', 'wcag21aa', 'wcag22aa', 'best-practice'],
      rules: {
        // Fenêtre d'application : ni titre de niveau 1 ni lien d'évitement, F6 mène d'un volet à l'autre.
        'page-has-heading-one': { enabled: false },
        region: { enabled: false },
        // Encore à l'essai dans axe : ce qu'un bouton montre doit être dans son nom (WCAG 2.5.3).
        'label-content-name-mismatch': { enabled: true },
      },
    })
    return violations.flatMap(({ id, nodes }) => nodes.map((node) => `${id} : ${node.html.slice(0, 160)} ${node.any[0]?.message ?? ''}`))
  })
  expect(found).toEqual([])
}

const STATES: Record<string, (app: App) => Promise<unknown>> = {
  main: async (app) => {
    await app.press('Control+Enter')
    await app.status.filter({ hasText: '201' }).waitFor()
    await app.page.locator('[data-zone=response] .cm-line').first().waitFor()
  },
  first: async (app) => app.page.locator('.preview').waitFor(),
  certificate: async (app) => {
    await app.press('Control+Enter')
    await app.status.waitFor()
  },
  missing: async (app) => {
    await app.press('Control+Enter')
    await app.page.getByLabel('Valeur pour Recette').waitFor()
  },
  slow: async (app) => {
    await app.press('Control+Enter')
    await app.page.getByRole('heading', { name: 'En attente' }).waitFor()
  },
  conflict: async (app) => {
    await app.address.fill('{{host}}/x')
    await app.page.getByRole('button', { name: 'Comparer' }).click()
    await app.page.locator('.cm-changedLine').first().waitFor()
  },
  unreadable: async (app) => {
    await app.row('Exporter les clients').dblclick()
    await app.page.getByRole('button', { name: 'Ouvrir le texte' }).click()
    await app.page.locator('.cm-faulty').first().waitFor()
  },
  inherited: async (app) => {
    await app.press('Control+e')
    await app.page.getByRole('menuitem', { name: 'Modifier les environnements' }).click()
    await app.page.getByRole('table', { name: 'Variables héritées' }).waitFor()
  },
  faulty: async (app) => {
    await app.row('Clients').first().focus()
    await app.press('Alt+Enter')
    await app.page.locator('.issue').first().waitFor()
  },
  unreachable: async (app) => app.page.getByRole('heading', { name: 'ne répond pas' }).waitFor(),
  copied: async (app) => app.page.getByRole('button', { name: 'Répondre' }).click(),
  renewed: async (app) => app.page.getByRole('button', { name: 'Répondre' }).click(),
}

for (const theme of ['dark', 'light'])
  for (const [scenario, prepare] of Object.entries(STATES))
    test(`${scenario}, ${theme}`, async ({ app }) => {
      await app.open(`scenario=${scenario}&theme=${theme}`)
      await prepare(app)
      await check(app)
    })

for (const environment of ['Local', 'Production', 'Sans environnement'])
  test(`environnement ${environment}`, async ({ app }) => {
    await app.open()
    await app.press('Control+Enter')
    await app.status.filter({ hasText: '201' }).waitFor()
    await app.environment(environment)
    await check(app)
  })

test('volets de la requête, menu, recherche et questions', async ({ app, page }) => {
  await app.open()
  for (const name of ['Paramètres', 'En-têtes', 'Authentification', 'Scripts', 'Tests', 'Variables']) {
    await app.requestTab(name).click()
    // Les outils d'une ligne n'apparaissent qu'au survol.
    if (name === 'Tests') await page.getByText('Ajouter une assertion').click()
    if (name === 'En-têtes') await page.locator('[data-row="1"]').hover()
    await check(app)
  }
  await page.getByRole('button', { name: 'Thème, langue et réglages' }).click()
  await check(app)
  await app.press('Escape', 'Control+k')
  await check(app)
  await app.type('clizzz')
  await expect(app.said).toHaveText('Aucun résultat.')
  await check(app)
  await app.press('Escape', 'Control+n')
  await expect(app.address).toBeFocused()
  await expect(app.address).toHaveValue('')
  await app.type('https://a.example/x')
  await app.press('Control+s')
  await app.question.waitFor()
  await check(app)
})

test('corbeille, question de production et recherche dans le corps', async ({ app, page }) => {
  await app.open()
  await page.locator('[data-zone=request] .cm-content').click()
  await app.press('Control+f')
  await check(app)
  await app.press('Escape')
  await app.environment('Production')
  await app.press('Control+Enter')
  await expect(page.getByRole('alertdialog', { name: 'Écrire en production ?' })).toHaveAccessibleDescription(/POST https:\/\/api\.boutique\.example\/clients/)
  await check(app)
  await app.press('Escape')
  await app.row('Supprimer un client').focus()
  await app.press('Delete')
  await check(app)
})

test('réglages d’un dossier, élément coupé, nom qui se tape, coffre à ouvrir ou à créer', async ({ app, page }) => {
  await app.open('scenario=faulty')
  await app.row('Clients').first().focus()
  await app.press('Alt+Enter')
  for (const name of ['Authentification', 'Variables', 'Réglages']) {
    await page.getByRole('tablist', { name: 'Réglages transmis' }).getByRole('tab', { name }).click()
    await check(app)
  }
  await app.row('Lister les factures').focus()
  await app.press('Control+x')
  await app.row('Lister les clients').focus()
  await app.press('F2')
  await check(app)
  for (const vault of ['locked', 'none']) {
    await app.open(`vault=${vault}`)
    await page.getByRole('contentinfo').getByRole('button', { name: /^Coffre/ }).click()
    await app.question.waitFor()
    await check(app)
  }
})

for (const theme of ['dark', 'light'])
  test(`composer, ${theme} : fichiers, OAuth 2.0, réglages, proxy, complétion, variables`, async ({ app, page }) => {
    test.setTimeout(60_000)
    const authentication = () => app.requestTab('Authentification').click()
    await app.open(`scenario=files&theme=${theme}`)
    await page.getByLabel('Fichier 1 de photo', { exact: true }).fill('/home/moi/Images/enseigne.png')
    await page.getByRole('button', { name: 'Autoriser ce fichier' }).waitFor()
    await page.getByRole('button', { name: 'Décrire les lignes' }).click()
    await check(app)
    await app.tab('Rembourser').click()
    await page.getByRole('radio').first().waitFor()
    await check(app)
    await app.open(`scenario=oauth&browser=never&theme=${theme}`)
    await authentication()
    await page.locator('.token').waitFor()
    await check(app)
    await app.tab('Rembourser').click()
    await authentication()
    await page.getByRole('button', { name: 'Obtenir un jeton' }).click()
    await page.getByRole('button', { name: 'Copier l’adresse', exact: true }).waitFor()
    await check(app)
    await app.open(`proxy=proxy.interne.example:3128&theme=${theme}`)
    await app.requestTab('Réglages').click()
    await page.getByRole('button', { name: 'Non contrôlé' }).click()
    await page.getByText('se faire passer').waitFor()
    await check(app)
    await app.address.fill('{{')
    await page.getByRole('listbox').waitFor()
    await check(app)
    await app.press('Enter')
    await app.press('ArrowLeft', 'ArrowLeft', 'ArrowLeft')
    await page.getByRole('tooltip').waitFor()
    await check(app)
    await app.press('F2')
    await app.question.waitFor()
    await check(app)
    await app.press('Escape', 'Control+a', 'Shift+ArrowLeft', 'F2')
    await app.open(`theme=${theme}`)
    await app.requestTab('En-têtes').click()
    await page.getByLabel('Valeur de X-Debug').dblclick()
    await check(app)
    await app.press('F2', 'Enter')
    await app.question.getByRole('alert').waitFor()
    await check(app)
  })

for (const theme of ['dark', 'light'])
  test(`régler et importer, ${theme}`, async ({ app, page }) => {
    test.setTimeout(60_000)
    await app.open(`manual=proxy.interne.example&password=1&theme=${theme}`)
    await app.press('Control+,')
    for (const name of ['Apparence', 'Envoi', 'Proxy', 'À propos']) {
      await app.question.getByRole('tab', { name }).click()
      await check(app)
    }
    await app.question.getByRole('tab', { name: 'Proxy' }).click()
    await app.question.getByRole('button', { name: 'Un script' }).click()
    await check(app)
    await app.question.getByRole('button', { name: 'Aucun proxy' }).click()
    await app.question.getByRole('tab', { name: 'Envoi' }).click()
    await app.question.getByRole('button', { name: 'Non contrôlés' }).click()
    await page.getByLabel('Délai maximal').fill('x')
    await app.press('Enter')
    await expect(page.getByLabel('Délai maximal')).toHaveAttribute('aria-invalid', 'true')
    await check(app)
    await app.press('Escape', 'Control+Shift+C')
    await app.question.getByRole('table').waitFor()
    await page.getByLabel('Choisir tous les cookies de .boutique.example').check()
    await check(app)
    await app.question.getByRole('button', { name: 'Ajouter' }).click()
    await app.press('Enter')
    await app.question.getByRole('alert').waitFor()
    await check(app)
    await app.press('Escape')
    await app.question.getByRole('table').waitFor()
    await app.press('Escape', 'Control+k')
    await app.type('importer')
    await app.press('Enter')
    await app.question.getByRole('listbox').waitFor()
    await check(app)
    await app.question.getByRole('button', { name: 'Importer' }).click()
    await app.question.getByRole('button', { name: 'Annuler l’import' }).waitFor()
    await check(app)
  })

for (const theme of ['dark', 'light'])
  test(`ce qu’une série laisse de côté, ${theme}`, async ({ app, page }) => {
    await app.open(`scenario=series&theme=${theme}`)
    await app.row('Supervision').click()
    await app.row('Tableaux').click({ button: 'right' })
    await page.getByRole('menuitem', { name: 'Exécuter…' }).click()
    await page.getByRole('button', { name: /^2 éléments laissés de côté/ }).click()
    await check(app)
  })

for (const theme of ['dark', 'light'])
  test(`exécuter en série, ${theme}`, async ({ app, page }) => {
    test.setTimeout(60_000)
    await app.open(`scenario=series&theme=${theme}`)
    await app.row('Boutique').click({ button: 'right' })
    await page.getByRole('menuitem', { name: 'Exécuter…' }).click()
    const items = page.getByRole('listbox', { name: 'Requêtes à exécuter' })
    await items.focus()
    await app.press('Space', 'ArrowDown', 'Control+x')
    await check(app)
    await page.getByRole('button', { name: 'Autoriser…' }).click()
    await page.getByRole('button', { name: /^Options/ }).click()
    await page.getByRole('button', { name: 'Choisir un fichier…' }).click()
    await page.getByRole('region', { name: 'Premières lignes de clients.csv' }).waitFor()
    await page.getByLabel('Itérations de front').fill('99')
    await check(app)
    await page.getByLabel('Itérations de front').fill('1')
    await app.press('Control+Enter')
    await expect(page.getByRole('button', { name: 'Relancer' })).toBeVisible()
    const entries = page.getByRole('listbox', { name: 'Requêtes de la série' })
    await entries.focus()
    await check(app)
    await app.press('End', 'Enter')
    await expect(page.getByRole('region', { name: 'Bilan' })).toContainText('introuvable')
    await check(app)
    await app.press('Escape')
    await entries.getByRole('option', { name: 'Rembourser' }).first().click()
    await expect(app.responseTab('Résultats 1/2')).toBeVisible()
    await check(app)
    await app.row('Clients').first().focus()
    await app.press('Alt+Enter')
    await page.getByRole('tablist', { name: 'Réglages transmis' }).getByRole('tab', { name: 'Réglages' }).click()
    await page.getByLabel('Étiquettes').fill('nuit,')
    await check(app)
  })

test('un dialogue ouvert avant tout geste rend le focus à l’adresse', async ({ app }) => {
  await app.open()
  await app.press('Control+k', 'Escape')
  await expect(app.address).toBeFocused()
})

test('contraste élevé de Windows : le choix et le focus se voient', async ({ app, page }) => {
  await page.emulateMedia({ forcedColors: 'active' })
  await app.open()
  // D'où la recherche s'ouvre, le focus y revient : une image lente ferait sinon croire qu'une flèche l'a perdu.
  await app.address.focus()
  await app.press('Control+k')
  const before = await page.screenshot()
  await app.press('ArrowDown')
  expect((await page.screenshot()).equals(before)).toBe(false)
  await app.press('Escape')
  const outline = (selector: string) => page.locator(selector).first().evaluate((element) => getComputedStyle(element).outlineStyle)
  expect(await outline('[data-zone=tabs] [aria-selected=true]')).toBe('solid')
  expect(await outline('[data-zone=request] [role=tab][aria-selected=true]')).toBe('solid')
  await app.address.focus()
  expect(await outline('[data-zone=address] .box')).toBe('solid')
})

test('ce qui change se dit : conflit, pli, déplacement, attente', async ({ app, page }) => {
  await app.open()
  await app.row('Lister les clients').focus()
  await app.press('Alt+ArrowDown')
  await expect(app.said).toHaveText('Ligne 2 sur 4')
  await app.press('Control+d')
  await expect(app.said).toHaveText('Copie créée')
  await app.press('Control+Enter')
  await expect(app.status).toContainText('201')
  // La forme arrive après le statut : plier un volet encore vide ne ferait rien.
  await page.locator('[data-zone=response] .fold').first().waitFor()
  await page.locator('[data-zone=response] .cm-line').first().click()
  await app.press('Enter')
  await expect(app.said).toHaveText(/^\d+ lignes repliées$/)
  await app.open('scenario=conflict')
  await app.address.fill('{{host}}/x')
  await expect(app.said).toHaveText(/modifié ailleurs/)
})

test('lire une réponse ou comparer : le focus et la ligne courante se voient', async ({ app, page }) => {
  await app.open()
  await app.press('Control+Enter')
  await expect(app.status).toContainText('201')
  const text = page.locator('[data-zone=response] .cm-content')
  await text.focus()
  await app.press('ArrowDown')
  const frame = (selector: string) => page.locator(selector).first().evaluate((element) => getComputedStyle(element, '::after').borderTopWidth)
  expect(await frame('[data-zone=response] .rows > div')).toBe('2px')
  const background = (selector: string) => page.locator(selector).first().evaluate((element) => getComputedStyle(element).backgroundColor)
  expect(await background('[data-zone=response] .cm-activeLine')).not.toBe('rgba(0, 0, 0, 0)')
  await app.open('scenario=conflict')
  await app.address.fill('{{host}}/x')
  await page.getByRole('button', { name: 'Comparer' }).click()
  await page.locator('.cm-merge-a .cm-line').first().waitFor()
  await page.getByRole('button', { name: 'Montrer tout le fichier' }).focus()
  await app.press('Tab')
  await expect(page.locator('.cm-merge-a .cm-content')).toBeFocused()
  expect(await frame('.cm-mergeViewEditor')).toBe('2px')
})

test('le menu du thème nomme ses deux jeux de choix', async ({ app, page }) => {
  await app.open()
  await page.getByRole('button', { name: 'Thème, langue et réglages' }).click()
  await expect(page.getByRole('group', { name: 'Thème' }).getByRole('menuitemradio', { checked: true })).toHaveCount(1)
  await expect(page.getByRole('group', { name: 'Langue' }).getByRole('menuitemradio', { checked: true })).toHaveCount(1)
})

test('la bulle d’une variable se laisse atteindre, et décrit le champ au clavier', async ({ app, page }) => {
  await app.open()
  await app.address.hover({ position: { x: 30, y: 15 } })
  const tip = page.getByRole('tooltip')
  const box = (await tip.boundingBox())!
  await page.mouse.move(box.x + 30, box.y + 20, { steps: 8 })
  await page.waitForTimeout(400)
  await expect(tip).toBeVisible()
  await page.mouse.move(700, 600)
  await expect(tip).toHaveCount(0)
  await app.address.focus()
  await app.press('Home', 'ArrowRight', 'ArrowRight', 'ArrowRight')
  await expect(app.address).toHaveAccessibleDescription(/recette\.boutique\.example/)
  // Ouverte au clavier, elle couvre peut-être un onglet : un clic dessus la ferme, sans quitter le champ.
  await tip.click()
  await expect(tip).toHaveCount(0)
  await expect(app.address).toBeFocused()
})

test('un échec de démarrage est affiché et annoncé', async ({ app, page }) => {
  await app.open('scenario=failing')
  await expect(page.locator('.banners')).toContainText('n’ont pas pu être relus')
  await expect(app.said).toContainText('n’ont pas pu être relus')
})

test('texte sélectionné : une seule couleur, dans les champs, le corps et la réponse', async ({ app, page }) => {
  await app.open()
  await app.press('Control+Enter')
  await page.locator('[data-zone=response] .cm-line span').first().waitFor()
  const text = await page.evaluate(() => {
    const probe = document.body.appendChild(document.createElement('i'))
    probe.style.color = 'var(--text)'
    return getComputedStyle(probe).color
  })
  for (const selector of ['[data-zone=address] input', '[data-zone=request] .cm-line span', '[data-zone=request] .cm-line .variable', '[data-zone=response] .cm-line span']) {
    const color = await page.locator(selector).last().evaluate((element) => getComputedStyle(element, '::selection').color)
    expect(color, selector).toBe(text)
  }
})

test('un problème se lit depuis le champ qu’il vise, case comprise', async ({ app, page }) => {
  await app.open('scenario=faulty')
  await app.row('Clients').first().focus()
  await app.press('Alt+Enter')
  const box = page.getByRole('checkbox', { name: 'Envoyer X-Service' })
  await expect(box).toHaveAttribute('aria-invalid', 'true')
  await expect(box).toHaveAccessibleDescription(/true ou false est attendu/)
  await expect(page.getByLabel('Valeur de X-Service')).not.toHaveAttribute('aria-invalid', 'true')
})

test('un secret refusé par le coffre le dit à son champ', async ({ app, page }) => {
  await app.open('fail=variableSave:secrets.busy')
  await app.requestTab('Variables').click()
  await page.getByRole('row', { name: 'jeton' }).getByRole('button', { name: 'Remplacer la valeur' }).click()
  await app.type('neuf')
  await app.press('Enter')
  const field = page.getByLabel('Nouvelle valeur de jeton')
  await expect(field).toHaveAttribute('aria-invalid', 'true')
  await expect(field).toHaveAccessibleDescription(/utilisé par une autre fenêtre/)
})

test('dans un tableau, chaque bouton dit de quelle ligne il parle', async ({ app, page }) => {
  await app.open('scenario=inherited')
  await app.press('Control+e')
  await page.getByRole('menuitem', { name: 'Modifier les environnements' }).click()
  await page.getByRole('table', { name: 'Variables héritées' }).waitFor()
  const names = async () => page.locator('#request-panel table button').evaluateAll((buttons) => buttons.filter((button) => (button as HTMLElement).offsetParent).map((button) => button.getAttribute('aria-label') ?? button.textContent))
  expect(new Set(await names()).size).toBe((await names()).length)
  await app.open('scenario=files')
  await page.getByLabel('Fichier 1 de photo', { exact: true }).waitFor()
  expect(new Set(await names()).size).toBe((await names()).length)
})

test('au-delà de vingt variables, la liste dit elle-même qu’elle est coupée', async ({ app, page }) => {
  await app.open('scenario=variables')
  await app.address.fill('{{')
  await expect(page.getByRole('listbox', { name: 'Suggestions' })).toHaveAccessibleDescription(/continuez à taper/)
})

test('le choix retenu parmi quelques-uns se voit au trait, pas seulement à la teinte', async ({ app }) => {
  await app.open()
  await app.press('Control+,')
  const shadow = (pressed: boolean) => app.question.locator(`[role=group] button[aria-pressed=${pressed}]`).first().evaluate((button) => getComputedStyle(button).boxShadow)
  expect(await shadow(true)).toContain('inset')
  expect(await shadow(false)).toBe('none')
})

for (const theme of ['dark', 'light'])
  test(`réglages d’une collection, paramètres ajoutés et valeurs à garder, ${theme}`, async ({ app, page }) => {
    test.setTimeout(60_000)
    const collection = async (tab: string) => {
      await app.row('Boutique').first().focus()
      await app.press('Alt+Enter')
      await page.getByRole('tablist', { name: 'Réglages transmis' }).getByRole('tab', { name: tab }).click()
    }
    await app.open(`proxy=proxy.interne.example:3128&account=ada&theme=${theme}`)
    await collection('Réglages')
    await page.getByRole('button', { name: 'Ajouter un certificat client' }).click()
    await page.getByRole('button', { name: 'Afficher les autorisations' }).click()
    await page.getByRole('list', { name: 'Serveurs autorisés' }).waitFor()
    await check(app)
    await collection('Scripts')
    await check(app)
    await page.getByLabel('Phase du script').selectOption({ label: 'Valeurs à garder' })
    await page.getByRole('button', { name: 'Garder une valeur' }).click()
    await check(app)
    await app.open(`scenario=oauth&theme=${theme}`)
    await app.tab('Rembourser').click()
    await app.requestTab('Authentification').click()
    await page.getByRole('group', { name: 'Renouveler d’office' }).getByRole('button', { name: 'Oui' }).click()
    for (const list of ['Ajouté à l’autorisation', 'Ajouté à la demande de jeton']) await page.getByRole('group', { name: list }).getByRole('button', { name: 'Ajouter un paramètre' }).click()
    await check(app)
  })
