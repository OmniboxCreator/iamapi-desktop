// Variables : ce que l'écran en dit quand elles ne sont pas encore lues ou illisibles, et ce que devient un secret dont on
// change le nom. Une erreur ici efface une valeur, ou l'écrit en clair dans un fichier partagé.

import type { Page } from '@playwright/test'
import { type App, expect, test } from './page'

const footer = (page: Page) => page.getByRole('contentinfo').first()
const secretSwitch = (page: Page, name: string) => page.getByRole('button', { name: `${name} : valeur secrète` })
/** Curseur dans la première variable de l'adresse. */
async function enterVariable(app: App) {
  await app.address.focus()
  await app.press('Home', 'ArrowRight', 'ArrowRight', 'ArrowRight')
}
async function edit(app: App, name: string) {
  await app.press('Control+k')
  await app.type(`modifier ${name}`)
  await app.press('Enter')
  await app.page.getByRole('region', { name: 'Nom et fichier' }).waitFor()
}

test.describe('pas encore lues, ou illisibles', () => {
  test('F2 juste après un changement d’environnement : la vraie valeur, jamais un champ vide', async ({ app, page }) => {
    await app.open('delay=variablesList:1000')
    await app.environment('Local')
    await enterVariable(app)
    await expect(page.locator('.tip')).toContainText('pas encore lues')
    await app.press('F2')
    await expect(app.question).toContainText('Modifier « host »')
    await expect(app.question.getByLabel('Valeur')).toHaveValue('http://localhost:8080')
    await app.press('Enter')
    await expect(app.question).toHaveCount(0)
    await expect(page.locator('.real')).toHaveText('http://localhost:8080/clients')
  })

  test('illisibles : rien ne s’ouvre, la raison se dit, et rien n’est écrit', async ({ app, page }) => {
    await app.open('scenario=faulty')
    await app.environment('Essais 2')
    await enterVariable(app)
    const [tip, announce] = [page.locator('.tip'), () => page.evaluate(() => void document.dispatchEvent(new Event('selectionchange')))]
    await expect(tip).toContainText('host')
    // Refermée par F2 ou Échap, la bulle ne revient pas couvrir les onglets quand la dernière flèche s'annonce après eux.
    await app.press('Escape')
    await announce()
    await expect(tip).toHaveCount(0)
    await app.press('ArrowRight')
    await expect(tip).toContainText('host')
    await app.press('F2')
    await expect(footer(page)).toContainText('en boucle')
    await announce()
    await expect(tip).toHaveCount(0)
    await expect(app.question).toHaveCount(0)
    await app.requestTab('Variables').click()
    const panel = page.locator('#request-panel')
    await expect(panel).toContainText('en boucle : Essais 2 → Essais → Essais 2')
    await expect(panel).not.toContainText('Aucune variable ici')
  })

  test('extraire sous un nom déjà pris se refuse, même avant leur lecture ; illisibles, rien ne se crée', async ({ app }) => {
    const extract = async (name: string) => {
      await app.address.focus()
      await app.press('End', ...Array<string>(7).fill('Shift+ArrowLeft'), 'F2')
      await expect(app.question).toContainText('clients')
      await app.type(name)
      await app.press('Enter')
    }
    await app.open('delay=variablesList:1000')
    await app.environment('Local')
    await extract('host')
    await expect(app.question.getByRole('alert')).toContainText('« host » existe déjà : environnement Local')
    await app.press('Escape')
    await expect(app.address).toHaveValue('{{host}}/clients')
    await app.open('fail=variablesList:store.unreachable')
    await extract('neuve')
    await expect(app.question.getByRole('alert')).toContainText('Ce dossier ne répond pas')
    await expect(app.question.getByLabel('Nom')).toBeFocused()
  })

  test('un secret qu’un autre niveau remplace ne s’écrit jamais en clair à la place du sien', async ({ app, page }) => {
    await app.open('delay=variablesList:1000')
    await edit(app, 'la collection boutique')
    await page.getByRole('tab', { name: 'Variables' }).click()
    await page.getByRole('button', { name: 'Ajouter une variable' }).click()
    await app.type('jeton')
    await secretSwitch(page, 'jeton').click()
    await expect(secretSwitch(page, 'jeton')).toHaveAttribute('aria-pressed', 'true')
    await app.environment('Local')
    await app.environment('Recette')
    await secretSwitch(page, 'jeton').click()
    await expect(footer(page)).toContainText('« jeton » est remplacée ici par : environnement Recette')
    await expect(app.question).toHaveCount(0)
    await expect(secretSwitch(page, 'jeton')).toHaveAttribute('aria-pressed', 'true')
    expect(await page.content()).not.toContain('rec-7f3a91c2')
  })
})

test.describe('secret renommé', () => {
  test('la valeur en cours de frappe suit le nouveau nom, même vidé puis retapé : aucune ligne fantôme', async ({ app, page }) => {
    for (const rename of [async () => app.press('End', '_', '2'), async () => { await app.press('Control+a', 'Delete'); await app.type('jeton_2') }]) {
      await app.open('scenario=inherited')
      await edit(app, 'environnement recette')
      await page.getByRole('row', { name: 'jeton' }).getByRole('button', { name: 'Remplacer la valeur' }).click()
      await app.type('nouveau-secret')
      await page.getByLabel('Nom, ligne 2').click()
      await rename()
      await app.press('Control+s')
      await expect(footer(page)).toContainText('enregistrées')
      await expect(page.getByLabel('Nom, ligne 2')).toHaveValue('jeton_2')
      await expect(page.getByLabel('Nom, ligne 6')).toHaveCount(0)
      await page.getByRole('row', { name: 'jeton_2' }).getByRole('button', { name: 'Afficher la valeur' }).click()
      await expect(page.getByText('nouveau-secret')).toBeVisible()
    }
  })

  test('retirer sa ligne abandonne la valeur en attente, et le dit : elle ne se recrée pas', async ({ app, page }) => {
    await app.open('scenario=inherited')
    await edit(app, 'environnement recette')
    await page.getByRole('row', { name: 'jeton' }).getByRole('button', { name: 'Remplacer la valeur' }).click()
    await app.type('nouveau-secret')
    await page.getByRole('button', { name: 'Retirer jeton' }).click()
    await app.press('Control+s')
    // Un seul message porte les deux, et reste jusqu'à ce qu'on le ferme : le second couvrait le premier en 50 ms.
    const message = footer(page).locator('.message.bad')
    await expect(message).toContainText(/Modifications de «\s*Recette\s*» enregistrées\. .*valeur abandonnée/)
    await expect(app.said).toContainText(/enregistrées.*valeur abandonnée/)
    await expect(message.getByRole('button', { name: 'Fermer' })).toBeVisible()
    // À l'écran aussi, dans la plus petite des fenêtres courantes : la barre d'état ne coupe qu'après les deux.
    await page.setViewportSize({ width: 1100, height: 700 })
    const isRead = await message.locator('.cut').evaluate((cut) => {
      const text = cut.firstChild!
      const range = document.createRange()
      const end = text.textContent!.indexOf('abandonnée') + 'abandonnée'.length
      range.setStart(text, end - 1)
      range.setEnd(text, end)
      return range.getBoundingClientRect().right <= cut.getBoundingClientRect().right
    })
    expect(isRead).toBe(true)
    await expect(page.getByRole('table', { name: 'Variables déclarées ici' })).not.toContainText('jeton')
    await expect(page.getByLabel('Nom, ligne 5')).toHaveCount(0)
  })

  test('sa valeur rangée se lit aussitôt sous son nouveau nom, enregistré ou non', async ({ app, page }) => {
    await app.open('delay=variablesList:400')
    await edit(app, 'environnement recette')
    const row = page.locator('[data-row="1"]')
    await expect(row).toContainText('••••')
    await page.getByLabel('Nom, ligne 2').fill('jeton_api')
    // Le temps que le cœur la relise, la ligne n'annonce rien de faux.
    await expect(row).not.toContainText('••••')
    await expect(row).not.toContainText('sans valeur')
    await expect(row).toContainText('••••')
    const value = async () => {
      await row.getByRole('button', { name: 'Afficher la valeur de jeton_api' }).click()
      await expect(row).toContainText('rec-7f3a91c2')
      await row.getByRole('button', { name: 'Masquer la valeur de jeton_api' }).click()
    }
    await value()
    // Toujours vrai en revenant sur l'onglet, tant que ce n'est pas enregistré.
    await app.tab('Rembourser').click()
    await app.tab('Recette').click()
    await expect(row).toContainText('••••')
    await page.getByLabel('Nom, ligne 2').click()
    await app.press('Control+s')
    await expect(footer(page)).toContainText('enregistrées')
    await expect(row).toContainText('••••')
    await value()
  })

  test('noms échangés, puis la valeur de l’un remplacée avant d’enregistrer : l’autre garde la sienne', async ({ app, page }) => {
    const name = (line: number) => page.getByLabel(`Nom, ligne ${line}`)
    const row = (at: number) => page.locator(`[data-row="${at}"]`)
    for (const isSaved of [true, false]) {
      await app.open()
      await app.requestTab('Variables').click()
      await app.pull({ runtime: { variables: ['api', 'cle'].map((name) => ({ name, secret: true })) } })
      const store = async (at: number, value: string) => {
        await row(at).getByRole('button', { name: /^Remplacer la valeur/ }).click()
        await app.type(value)
        await app.press('Enter')
        await expect(footer(page)).toContainText('remplacée')
        await expect(row(at)).toContainText('••••')
      }
      await store(0, 'valeur-api')
      await store(1, 'valeur-cle')
      // Pas plus vite que le cœur ne reçoit chaque nom.
      for (const [line, to] of [[1, 'autre'], [2, 'api'], [1, 'cle']] as const) {
        await name(line).fill(to)
        await expect(row(line - 1).getByRole('button', { name: `Afficher la valeur de ${to}` })).toBeVisible()
      }
      await store(0, 'neuve')
      const show = async (at: number, value: string) => {
        await row(at).getByRole('button', { name: /^Afficher la valeur/ }).click()
        await expect(row(at)).toContainText(value)
        await row(at).getByRole('button', { name: /^Masquer la valeur/ }).click()
      }
      await show(1, 'valeur-cle')
      await name(2).click()
      if (isSaved) await app.press('Control+s')
      else
        for (const [line, back] of [[1, 'autre'], [2, 'cle'], [1, 'api']] as const) {
          await app.press('Control+z')
          await expect(name(line)).toHaveValue(back)
          await expect(row(line - 1).getByRole('button', { name: `Afficher la valeur de ${back}` })).toBeVisible()
        }
      await expect(name(1)).toHaveValue(isSaved ? 'cle' : 'api')
      if (isSaved) await expect(footer(page)).toContainText('enregistrée')
      await show(0, 'neuve')
      await show(1, 'valeur-cle')
    }
  })
})

test('deux annulations d’affilée après un échange de noms : chaque secret reste à sa ligne', async ({ app, page }) => {
  const name = (line: number) => page.getByLabel(`Nom, ligne ${line}`)
  const row = (at: number) => page.locator(`[data-row="${at}"]`)
  await app.open()
  await app.requestTab('Variables').click()
  await app.pull({ runtime: { variables: ['api', 'cle'].map((name) => ({ name, secret: true })) } })
  for (const [at, value] of ['valeur-api', 'valeur-cle'].entries()) {
    await row(at).getByRole('button', { name: /^Remplacer la valeur/ }).click()
    await app.type(value)
    await app.press('Enter')
    await expect(row(at)).toContainText('••••')
  }
  for (const [line, to] of [[1, 'autre'], [2, 'api'], [1, 'cle']] as const) {
    await name(line).fill(to)
    await expect(row(line - 1).getByRole('button', { name: `Afficher la valeur de ${to}` })).toBeVisible()
  }
  await name(1).click()
  await app.press('Control+z', 'Control+z')
  await expect(name(1)).toHaveValue('autre')
  await expect(name(2)).toHaveValue('cle')
  await app.press('Control+s')
  await expect(footer(page)).toContainText('« Créer un client » enregistrée')
  for (const [at, value] of ['valeur-api', 'valeur-cle'].entries()) {
    await row(at).getByRole('button', { name: /^Afficher la valeur/ }).click()
    await expect(row(at)).toContainText(value)
  }
})

/** Un nom se tape lettre par lettre : il passe par d'autres, dont ceux de ses voisines. */
test.describe('un nom qui passe par celui d’un autre secret', () => {
  const pull = (app: App, variables: Array<object>) => app.pull({ runtime: { variables } })
  const typed = (page: Page, name: string) => page.getByLabel(`Nouvelle valeur de ${name}`, { exact: true })
  const button = (page: Page, name: string) => page.getByRole('button', { name, exact: true })
  const show = async (page: Page, name: string) => {
    await button(page, `Afficher la valeur de ${name}`).click()
    return page.getByRole('row').filter({ has: button(page, `Masquer la valeur de ${name}`) }).last()
  }
  const store = async (app: App, page: Page, values: Record<string, string>) => {
    for (const [name, value] of Object.entries(values)) {
      await button(page, `Remplacer la valeur de ${name}`).click()
      await app.type(value)
      await app.press('Enter')
      await expect(footer(page)).toContainText(`Valeur de ${name} remplacée`)
    }
  }

  test('une variable neuve ne prend pas la valeur qui attend sous le nom qu’elle traverse', async ({ app, page }) => {
    await app.open()
    await edit(app, 'environnement recette')
    await button(page, 'Remplacer la valeur de jeton').click()
    await app.type('jeton-neuf')
    await button(page, 'Ajouter une variable').click()
    await app.type('jeton_admin')
    await app.press('Tab')
    await app.type('valeur-admin')
    await secretSwitch(page, 'jeton_admin').click()
    await app.question.getByRole('button', { name: 'Mettre au coffre' }).click()
    await expect(secretSwitch(page, 'jeton_admin')).toHaveAttribute('aria-pressed', 'true')
    await expect(typed(page, 'jeton')).toHaveValue('jeton-neuf')
    await expect(typed(page, 'jeton_admin')).toHaveCount(0)
    await app.press('Control+s')
    await expect(footer(page)).toContainText('enregistrées')
    await expect(await show(page, 'jeton')).toContainText('jeton-neuf')
    await expect(await show(page, 'jeton_admin')).toContainText('valeur-admin')
  })

  test('un secret renommé, au-dessus ou au-dessous, laisse la valeur de l’autre à sa ligne, même en quittant le volet', async ({ app, page }) => {
    for (const rank of [0, 1]) {
      await app.open()
      await app.requestTab('Variables').click()
      const [mine, other] = [{ name: 'api', secret: true }, { name: 'key', secret: true }]
      await pull(app, rank ? [mine, other] : [other, mine])
      await button(page, 'Remplacer la valeur de api').click()
      await app.type('valeur-api')
      await page.getByLabel(`Nom, ligne ${rank + 1}`).click()
      await app.press('Control+a')
      await app.type('api')
      const line = (at: number) => page.locator(`[data-row="${at}"]`)
      for (const back of [false, true]) {
        if (back) {
          await app.requestTab('En-têtes').click()
          await app.requestTab('Variables').click()
        }
        await expect(typed(page, 'api')).toHaveCount(1)
        await expect(line(1 - rank).getByLabel('Nouvelle valeur de api')).toHaveValue('valeur-api')
      }
      await page.getByLabel(`Nom, ligne ${rank + 1}`).click()
      await app.press('End')
      await app.type('_key')
      await typed(page, 'api').press('Enter')
      await expect(footer(page)).toContainText('Valeur de api remplacée')
      await expect(await show(page, 'api')).toContainText('valeur-api')
      await expect(line(rank)).toContainText('sans valeur')
    }
  })

  test('annuler un déplacement déjà enregistré laisse la valeur qui attend à sa ligne', async ({ app, page }) => {
    await app.open()
    await app.requestTab('Variables').click()
    await pull(app, ['api', 'key'].map((name) => ({ name, secret: true })))
    await store(app, page, { api: 'ancienne-api', key: 'ancienne-key' })
    await page.getByLabel('Nom, ligne 1').click()
    await app.press('Alt+ArrowDown', 'Control+s')
    await expect(footer(page)).toContainText('« Créer un client » enregistrée')
    await button(page, 'Remplacer la valeur de api').click()
    await app.type('neuve-api')
    await page.getByLabel('Nom, ligne 1').click()
    await app.press('Control+z')
    await expect(page.getByLabel('Nom, ligne 1')).toHaveValue('api')
    await app.requestTab('En-têtes').click()
    await app.requestTab('Variables').click()
    await expect(typed(page, 'api')).toHaveValue('neuve-api')
    await expect(typed(page, 'key')).toHaveCount(0)
    await app.press('Control+s')
    await expect(await show(page, 'api')).toContainText('neuve-api')
    await expect(await show(page, 'key')).toContainText('ancienne-key')
  })

  test('chaque ligne montre sa propre valeur, ou « sans valeur »', async ({ app, page }) => {
    await app.open()
    await app.requestTab('Variables').click()
    await pull(app, ['api', 'key', 'vide'].map((name) => ({ name, secret: true })))
    await store(app, page, { api: 'valeur-api', key: 'valeur-key' })
    const rename = async (line: number, name: string) => {
      await page.getByLabel(`Nom, ligne ${line}`).click()
      await app.press('Control+a')
      await app.type('api')
      // Le temps d'une relecture : ce nom est bien celui d'un secret rempli.
      await expect(page.getByRole('button', { name: 'Afficher la valeur de api', exact: true })).toHaveCount(2)
      await app.press('End')
      await app.type(name)
    }
    await rename(2, '_key')
    const [renamed, empty] = [page.locator('[data-row="1"]'), page.locator('[data-row="2"]')]
    await expect(renamed).toContainText('••••')
    await expect(await show(page, 'api_key')).toContainText('valeur-key')
    await rename(3, '_vide')
    await expect(empty).toContainText('sans valeur')
    await expect(await show(page, 'api')).toContainText('valeur-api')
  })
})

test.describe('deux lignes du même nom : seule celle qui sert change', () => {
  const own = (page: Page) => page.getByRole('table', { name: 'Variables déclarées ici' })
  const valueOf = (page: Page, name: string) => own(page).getByLabel(`Valeur de ${name}`, { exact: true })
  const pull = (app: App, variables: Array<object>) => app.pull({ runtime: { variables } })

  test('F2 dans une requête : la valeur gardée dans la ligne décochée reste', async ({ app, page }) => {
    await app.open()
    await pull(app, [{ name: 'id', value: '4182' }, { name: 'id', value: '9999-autre-client', disabled: true }])
    await app.address.fill('{{host}}/clients/{{id}}')
    await expect(page.locator('.real')).toContainText('/clients/4182')
    await app.press('End', 'ArrowLeft', 'ArrowLeft', 'ArrowLeft', 'F2')
    await expect(app.question.getByLabel('Valeur')).toHaveValue('4182')
    await app.type('5000')
    await app.press('Enter')
    await expect(page.locator('.real')).toContainText('/clients/5000')
    await app.requestTab('Variables').click()
    await expect(valueOf(page, 'id').nth(0)).toHaveValue('5000')
    await expect(valueOf(page, 'id').nth(1)).toHaveValue('9999-autre-client')
  })

  test('deux actives : la dernière sert, et c’est elle que F2 montre et change', async ({ app, page }) => {
    await app.open()
    await pull(app, [{ name: 'id', value: 'premier' }, { name: 'id', value: 'second' }])
    await app.address.fill('{{host}}/clients/{{id}}')
    await expect(page.locator('.real')).toContainText('/clients/second')
    await app.press('End', 'ArrowLeft', 'ArrowLeft', 'ArrowLeft', 'F2')
    await expect(app.question.getByLabel('Valeur')).toHaveValue('second')
    await app.type('troisieme')
    await app.press('Enter')
    await expect(page.locator('.real')).toContainText('/clients/troisieme')
    await app.requestTab('Variables').click()
    await expect(valueOf(page, 'id').nth(0)).toHaveValue('premier')
  })

  test('« Remplacer » un secret, coché ou non, laisse sa voisine en clair', async ({ app, page }) => {
    for (const isSecretOff of [false, true]) {
      await app.open()
      await app.requestTab('Variables').click()
      await pull(app, [{ name: 'cle', secret: true, disabled: isSecretOff || undefined }, { name: 'cle', value: 'ancienne-cle-publique', disabled: !isSecretOff || undefined }])
      await own(page).getByRole('button', { name: 'Remplacer la valeur' }).click()
      await app.type('nouveau-secret')
      await app.press('Enter')
      await expect(footer(page)).toContainText('Valeur de cle remplacée')
      await expect(valueOf(page, 'cle')).toHaveValue('ancienne-cle-publique')
      await expect(page.getByLabel('Nom, ligne 3')).toHaveCount(0)
    }
  })

  test('F2 depuis une requête, dans le fichier de l’environnement : même règle', async ({ app, page }) => {
    await app.open()
    await edit(app, 'environnement recette')
    await page.getByRole('button', { name: 'Ajouter une variable' }).click()
    await app.type('host')
    await app.press('Tab')
    await app.type('https://ancienne-recette.example')
    await own(page).getByRole('checkbox', { name: 'Employer host' }).nth(1).uncheck()
    await app.press('Control+s')
    await expect(footer(page)).toContainText('enregistrées')
    await app.tab('Créer un client').click()
    await enterVariable(app)
    await app.press('F2')
    await expect(app.question.getByLabel('Valeur')).toHaveValue('https://recette.boutique.example')
    await app.type('https://neuve.example')
    await app.press('Enter')
    await expect(page.locator('.real')).toHaveText('https://neuve.example/clients')
    await app.tab('Recette').click()
    await expect(valueOf(page, 'host').nth(0)).toHaveValue('https://neuve.example')
    await expect(valueOf(page, 'host').nth(1)).toHaveValue('https://ancienne-recette.example')
  })

  test('un secret renommé vers un nom déjà pris n’efface pas la valeur de l’autre', async ({ app, page }) => {
    await app.open('scenario=inherited')
    await edit(app, 'environnement recette')
    await page.getByRole('row', { name: 'jeton' }).getByRole('button', { name: 'Remplacer la valeur' }).click()
    await app.type('nouveau-secret')
    await page.getByLabel('Nom, ligne 2').fill('port')
    await app.press('Control+s')
    await expect(footer(page)).toContainText('enregistrées')
    await expect(valueOf(page, 'port')).toHaveValue('8443')
  })
})

test('un secret en attente renommé comme un autre secret ne remplace pas sa valeur au coffre', async ({ app, page }) => {
  await app.open()
  await app.requestTab('Variables').click()
  await app.pull({ runtime: { variables: [{ name: 'cle_a', secret: true }, { name: 'cle_b', secret: true }] } })
  const fill = async (name: string, value: string) => {
    await page.getByRole('row', { name }).getByRole('button', { name: 'Remplacer la valeur' }).click()
    await app.type(value)
  }
  await fill('cle_b', 'valeur-de-b')
  await app.press('Enter')
  await expect(footer(page)).toContainText('Valeur de cle_b remplacée')
  await fill('cle_a', 'valeur-de-a')
  await page.getByLabel('Nom, ligne 1').fill('cle_b')
  await app.press('Control+s')
  await expect(footer(page)).toContainText('une valeur par nom')
  await page.getByLabel('Nom, ligne 1').fill('cle_a')
  await app.press('Control+s')
  await expect(footer(page)).toContainText('« Créer un client » enregistrée')
  await page.getByRole('row', { name: 'cle_b' }).getByRole('button', { name: 'Afficher la valeur' }).click()
  await expect(page.getByText('valeur-de-b')).toBeVisible()
})

test('rendre secrète une variable à variantes : celles qui seront perdues se lisent, et Entrée renonce', async ({ app, page }) => {
  await app.open('scenario=inherited')
  await edit(app, 'environnement recette')
  await secretSwitch(page, 'region').focus()
  await app.press('Enter')
  await expect(app.question).toContainText('Francfort')
  await expect(app.question.getByRole('button', { name: 'Annuler' })).toBeFocused()
  await app.press('Enter')
  await expect(app.question).toHaveCount(0)
  await expect(page.getByRole('button', { name: 'region : Paris, changer' })).toBeVisible()
  await secretSwitch(page, 'region').click()
  await app.question.getByRole('button', { name: 'Mettre au coffre' }).click()
  await expect(secretSwitch(page, 'region')).toHaveAttribute('aria-pressed', 'true')
})

test('une ligne qu’un collègue insère au-dessus ne prend pas la valeur en attente', async ({ app, page }) => {
  await app.open()
  await app.requestTab('Variables').click()
  await app.pull({ runtime: { variables: [{ name: 'premier', secret: true }] } })
  await page.getByRole('row', { name: 'premier' }).getByRole('button', { name: 'Remplacer la valeur' }).click()
  await app.type('valeur-du-premier')
  await app.pull({ runtime: { variables: [{ name: 'insere', secret: true }, { name: 'premier', secret: true }] } })
  await expect(page.getByLabel('Nom, ligne 1')).toHaveValue('insere')
  await expect(page.getByLabel('Nouvelle valeur de premier')).toHaveValue('valeur-du-premier')
  await expect(page.getByLabel('Nouvelle valeur de insere')).toHaveCount(0)
})

test('coffre illisible : un secret n’est pas dit « sans valeur »', async ({ app, page }) => {
  for (const vault of ['refused', 'damaged']) {
    await app.open(`vault=${vault}`)
    await expect(page.locator('.echo')).toContainText('{{jeton}} : Coffre indisponible')
    await app.requestTab('Variables').click()
    await expect(page.getByRole('row', { name: 'jeton' })).toContainText('Coffre indisponible')
    await expect(page.locator('#request-panel .bad')).toHaveCount(0)
  }
})

test('après un secret rangé au coffre, Ctrl+Z ne le rend pas', async ({ app, page }) => {
  await app.open()
  await app.requestTab('En-têtes').click()
  await page.getByRole('button', { name: 'Ajouter un en-tête' }).click()
  await page.evaluate(() => navigator.clipboard.writeText('Authorization: Bearer secret-colle-123\nX-Autre: b'))
  await app.press('Control+v')
  await page.getByLabel('Valeur de Authorization').focus()
  await app.press('Enter')
  await expect(page.getByLabel('Valeur de Authorization')).toHaveValue('{{secret}}')
  await page.getByRole('button', { name: 'Retirer X-Autre' }).focus()
  for (let i = 0; i < 4; i++) await app.press('Control+z')
  await expect(page.getByLabel('Valeur de Authorization')).toHaveValue('{{secret}}')
  expect(await page.content()).not.toContain('secret-colle-123')
})

test('une valeur en clair révélée se remasque quand la fenêtre perd le focus', async ({ app, page }) => {
  await app.open('scenario=faulty')
  await edit(app, 'environnement recette')
  const row = page.getByRole('row', { name: 'jeton' })
  await row.getByRole('button', { name: 'Afficher la valeur' }).click()
  await expect(row).toContainText('rec-ecrit-en-clair')
  await page.evaluate(() => dispatchEvent(new Event('blur')))
  await expect(row).not.toContainText('rec-ecrit-en-clair')
})

test('modifier une valeur à variantes ou typée garde le reste, et un nom secret va toujours au coffre', async ({ app, page }) => {
  await app.open('scenario=inherited')
  await app.address.fill('https://a.example/{{region}}')
  await app.press('End', 'ArrowLeft', 'ArrowLeft', 'ArrowLeft', 'F2')
  await expect(app.question.getByLabel('Valeur')).toHaveValue('eu-west-3')
  await app.type('eu-ouest')
  await app.press('Enter')
  await expect(page.locator('.real')).toHaveText('https://a.example/eu-ouest')
  await edit(app, 'environnement recette')
  await page.getByRole('button', { name: 'region : Paris, changer' }).click()
  await expect(page.getByRole('menuitemradio', { name: 'Francfort' })).toContainText('eu-central-1')
})

test.describe('éditeur d’environnement', () => {
  const side = (page: Page) => page.getByRole('region', { name: 'Réglages', exact: true })

  test('une protection refusée se voit : la case revient, et dit pourquoi', async ({ app, page }) => {
    await app.open('fail=environmentProtect:ui.settings_write')
    await edit(app, 'environnement recette')
    const box = page.getByLabel('Demander avant d’écrire')
    await box.focus()
    await app.press('Space')
    await expect(side(page).getByRole('alert')).toContainText('n’ont pas pu être enregistrés')
    await expect(box).not.toBeChecked()
    await expect(box).toHaveAccessibleDescription(/n’ont pas pu être enregistrés/)
  })

  test('une couleur mal écrite reste dans son champ, jamais dans le fichier, et se dit en rouge', async ({ app, page }) => {
    await app.open()
    await edit(app, 'environnement local')
    const field = side(page).getByLabel('Autre')
    await field.fill('rouge')
    await expect(field).toHaveAttribute('aria-invalid', 'true')
    await expect(field).toHaveAccessibleDescription(/Six chiffres/)
    const bad = await page.evaluate(() => {
      const probe = document.body.appendChild(document.createElement('i'))
      probe.style.color = 'var(--bad)'
      return getComputedStyle(probe).color
    })
    await expect(side(page).getByText('Six chiffres hexadécimaux')).toHaveCSS('color', bad)
    await expect(footer(page)).not.toContainText('à enregistrer')
    // Ni dans un autre environnement : la saisie n'est qu'à celui-ci.
    await side(page).getByRole('button', { name: 'Recette', exact: true }).click()
    await expect(page.getByRole('region', { name: 'Nom et fichier' }).getByRole('heading', { name: 'Recette' })).toBeVisible()
    await expect(field).toHaveValue('')
    await app.tab('Local').click()
    await field.fill('#5B9BFE')
    await expect(field).not.toHaveAttribute('aria-invalid', 'true')
    await app.press('Control+s')
    await expect(footer(page)).toContainText('enregistrées')
    await expect(field).toHaveValue('#5B9BFE')
  })

  test('un parent écrit dans le texte du fichier se retrouve à l’écran', async ({ app, page }) => {
    await app.open('scenario=inherited')
    await edit(app, 'environnement local')
    await expect(side(page)).toContainText('Aucun')
    await page.getByRole('button', { name: 'Actions sur Local' }).click()
    await page.getByRole('menuitem', { name: 'Ouvrir le texte' }).click()
    await expect(page.locator('.cm-content')).toContainText('name: Local')
    await page.locator('.cm-content').click()
    await app.press('Control+Home')
    await app.type('extends: Commun\n')
    await page.getByRole('button', { name: 'Revenir au formulaire' }).click()
    await expect(side(page).getByRole('button', { name: 'Commun', exact: true }).first()).toBeVisible()
    await expect(page.getByRole('table', { name: 'Variables héritées' }).getByRole('row', { name: 'langue' })).toContainText('environnement Commun')
    // Même route pour un dossier, par son menu, et pour une requête, par la recherche partout.
    await app.row('Clients').first().focus()
    await app.press('Alt+Enter')
    await page.getByRole('button', { name: 'Actions sur Clients' }).click()
    await page.getByRole('menuitem', { name: 'Ouvrir le texte' }).click()
    await expect(page.locator('.cm-content')).toContainText('X-Service')
    await app.tab('Créer un client').click()
    await app.press('Control+k')
    await app.type('ouvrir le texte')
    await app.press('Enter')
    await expect(page.locator('.cm-content')).toContainText('method: POST')
  })
})

test('un environnement choisit de qui il hérite, dans quel ordre, et ses valeurs suivent', async ({ app, page }) => {
  await app.open('scenario=inherited')
  await edit(app, 'environnement démonstration')
  const parents = page.getByRole('region', { name: 'Réglages', exact: true }).getByRole('list', { name: 'Hérite de' })
  const inherited = page.getByRole('table', { name: 'Variables héritées' })
  const add = page.getByRole('button', { name: 'Ajouter un parent' })
  await expect(parents).toHaveCount(0)
  await add.focus()
  await app.press('Enter')
  // Ni lui-même, ni un parent déjà là.
  await expect(page.getByRole('menuitem', { name: 'Démonstration' })).toHaveCount(0)
  await page.getByRole('menuitem', { name: 'Commun' }).click()
  await expect(parents.getByRole('listitem')).toHaveText([/Commun/])
  await expect(inherited).toContainText('environnement Commun')
  await add.click()
  await expect(page.getByRole('menuitem', { name: 'Commun' })).toHaveCount(0)
  await page.getByRole('menuitem', { name: 'Production' }).click()
  await expect(parents.getByRole('listitem')).toHaveText([/Commun/, /Production/])
  await parents.getByRole('button', { name: 'Monter : Production' }).click()
  await expect(parents.getByRole('listitem')).toHaveText([/Production/, /Commun/])
  await app.press('Control+s')
  await expect(footer(page)).toContainText('enregistrées')
  await app.press('Control+k')
  await app.type('ouvrir le texte')
  await app.press('Enter')
  await expect(page.locator('.cm-content')).toContainText(/extends:\s*- Production\s*- Commun/)
  await page.getByRole('button', { name: 'Revenir au formulaire' }).click()

  await parents.getByRole('button', { name: 'Retirer Production' }).click()
  await parents.getByRole('button', { name: 'Retirer Commun' }).click()
  await expect(parents).toHaveCount(0)
  await expect(add).toBeFocused()
  await expect(inherited).not.toContainText('environnement Commun')
})

test('un parent qui hérite déjà de lui : la boucle se dit, et se défait d’ici', async ({ app, page }) => {
  await app.open('scenario=inherited')
  await edit(app, 'environnement commun')
  await page.getByRole('button', { name: 'Ajouter un parent' }).click()
  await page.getByRole('menuitem', { name: 'Recette' }).click()
  const side = page.getByRole('region', { name: 'Réglages', exact: true })
  await expect(side.getByRole('alert')).toBeVisible()
  await side.getByRole('button', { name: 'Retirer Recette' }).click()
  await expect(side.getByRole('alert')).toHaveCount(0)
})

test('le type d’une variable se choisit, au clavier : un objet se lit alors par morceaux', async ({ app, page }) => {
  await app.open()
  await edit(app, 'environnement recette')
  await page.getByRole('button', { name: 'Ajouter une variable' }).click()
  await app.type('client')
  await page.getByLabel('Valeur de client').fill('{"ville": "Lyon"}')
  await page.getByRole('button', { name: 'Type de client : texte' }).focus()
  await app.press('Enter')
  await page.getByRole('menuitemradio', { name: 'objet' }).click()
  await expect(page.getByRole('button', { name: 'Type de client : objet' })).toBeFocused()
  await expect(page.getByLabel('Valeur de client')).toHaveValue('{"ville": "Lyon"}')
  await app.press('Control+s')
  await expect(footer(page)).toContainText('enregistrées')
  await app.press('Control+k')
  await app.type('ouvrir le texte')
  await app.press('Enter')
  await expect(page.locator('.cm-content')).toContainText(/type: object\s*data:/)
  await page.getByRole('button', { name: 'Revenir au formulaire' }).click()

  // Un secret aussi, sans que sa valeur bouge.
  await page.getByRole('button', { name: 'Type de jeton : texte' }).click()
  await page.getByRole('menuitemradio', { name: 'nombre' }).click()
  await page.getByRole('row', { name: 'jeton' }).getByRole('button', { name: 'Afficher la valeur' }).click()
  await expect(page.getByText('rec-7f3a91c2')).toBeVisible()
})
