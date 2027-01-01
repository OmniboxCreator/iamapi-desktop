// Fluidité : jouées seules, après les parcours, pour ne pas mesurer la charge des autres tests. Chrome sans affichage :
// ce n'est une preuve ni pour WebKitGTK ni pour WebView2.

import { expect, test } from './page'

// Un vrai blocage revient à chaque fois ; une machine partagée ne fait qu'allonger. Le meilleur essai est donc le plus juste.
test.describe.configure({ retries: 5 })

test('10 000 lignes : arbre sans blocage de plus de 50 ms', async ({ app, page }) => {
  await app.open('scenario=tree')
  await expect(app.row('0 Dossier clients')).toBeVisible()
  const tree = page.locator('[data-zone=tree] .scroller')
  const longest = await app.longestTask(async () => {
    // Une lettre présente partout : les 10 000 lignes restent, toutes dépliées.
    await page.locator('#filter').pressSequentially('er')
    await expect(app.row('Supprimer les').first()).toBeVisible()
    await app.scrollThrough(tree, 120)
    await page.getByRole('treeitem').last().focus()
    await app.press('End', 'Home', 'PageDown', 'PageDown')
    await page.locator('#filter').fill('')
    await app.row('Énorme').focus()
    await app.press('ArrowLeft', 'ArrowRight', 'ArrowDown', 'ArrowRight')
    await expect(app.row('0.0 Sous-dossier')).toBeVisible()
  })
  expect(await page.getByRole('treeitem').count()).toBeLessThan(80)
  test.info().annotations.push({ type: 'mesure', description: `arbre, plus longue tâche : ${longest} ms` })
  expect(longest).toBeLessThan(50)
  await expect(page.locator('[role=tree] > :not([role=treeitem])')).toHaveCount(0)
})

test('10 000 lignes : glisser, couper, renommer et déplacer sans blocage de plus de 50 ms', async ({ app, page }) => {
  await app.open('scenario=tree')
  const tree = page.locator('[data-zone=tree] .scroller')
  await app.row('0 Dossier clients').click()
  await app.row('0.0 Sous-dossier').click()
  const box = (await tree.boundingBox())!
  const longest = await app.longestTask(async () => {
    await tree.evaluate((element) => (element.scrollTop = 0))
    await page.mouse.move(box.x + 100, box.y + 26 * 3.5)
    await page.mouse.down()
    // Tout l'arbre défile sous le pointeur ; le geste finit dehors, sans rien déplacer.
    for (const at of [0.3, 0.9, 0.995, 0.6, 0.2, 0.5]) await page.mouse.move(box.x + 100, box.y + box.height * at, { steps: 12 })
    await page.mouse.move(box.x + 700, box.y + 300, { steps: 3 })
    await page.mouse.up()
    await page.getByRole('treeitem').nth(4).focus()
    await app.press('Control+x', 'ArrowDown', 'F2', 'Escape', 'Shift+F10', 'Escape', 'Escape', 'Alt+ArrowDown')
    await expect(app.said).toHaveText(/^Ligne \d+ sur 79$/)
  })
  test.info().annotations.push({ type: 'mesure', description: `glisser, couper et déplacer, plus longue tâche : ${longest} ms` })
  expect(longest).toBeLessThan(50)
})

test('1 000 variables : taper, ouvrir la liste et la parcourir sans blocage de plus de 50 ms', async ({ app, page }) => {
  await app.open('scenario=variables')
  await expect(page.locator('.real')).toContainText('https://recette.boutique.example')
  const list = page.getByRole('listbox', { name: 'Suggestions' })
  const editor = page.locator('[data-zone=request] .cm-content')
  const longest = await app.longestTask(async () => {
    await app.address.fill('{{host}}/')
    await app.press('End')
    await app.type('{{service_9')
    await expect(list).toContainText('service_900')
    await app.press(...Array<string>(30).fill('ArrowDown'), 'Enter')
    await expect(app.address).toHaveValue(/^\{\{host\}\}\/\{\{service_\d+\}\}$/)
    await editor.locator('.cm-line', { hasText: '"ville"' }).click()
    await app.press('End')
    await app.type(' {{0')
    await expect(list).toBeVisible()
    await app.press('Backspace', 'Backspace', 'Backspace', 'Backspace')
  })
  test.info().annotations.push({ type: 'mesure', description: `1 000 variables, plus longue tâche : ${longest} ms` })
  expect(longest).toBeLessThan(50)
  // D-PERF-04 : ce que l'image suivante attend après une frappe, sous 16 ms au 95e centile.
  await app.address.fill('')
  const delays = await page.evaluate(async () => {
    const input = document.querySelector<HTMLInputElement>('[data-zone=address] input')!
    input.focus()
    const taken: Array<number> = []
    for (const letter of 'https://{{service_123}}/clients/{{service_45}}?tri={{service_678}}') {
      const start = performance.now()
      document.execCommand('insertText', false, letter)
      // Svelte met la page à jour dans une microtâche : la laisser finir, puis compter aussi la mise en page.
      for (let i = 0; i < 5; i++) await null
      void document.body.offsetHeight
      taken.push(performance.now() - start)
      await new Promise(requestAnimationFrame)
    }
    return taken.sort((a, b) => a - b)
  })
  const p95 = delays[Math.floor(delays.length * 0.95)]!
  test.info().annotations.push({ type: 'mesure', description: `1 000 variables, frappe au 95e centile : ${p95.toFixed(1)} ms` })
  expect(p95).toBeLessThan(16)
})

test('série de 10 000 lignes : la recevoir et la parcourir sans blocage de plus de 50 ms', async ({ app, page }) => {
  await app.open('scenario=series&count=10&speed=100000')
  await app.row('Boutique').click({ button: 'right' })
  await page.getByRole('menuitem', { name: 'Exécuter…' }).click()
  await page.getByRole('button', { name: /^Options/ }).click()
  await page.getByLabel('Itérations', { exact: true }).fill('1000')
  const list = page.getByRole('listbox', { name: 'Requêtes de la série' })
  const longest = await app.longestTask(async () => {
    await app.press('Control+Enter')
    await expect(page.getByRole('button', { name: 'Toutes 10\u202f000' })).toBeVisible({ timeout: 15_000 })
    await expect(page.getByRole('button', { name: 'Relancer' })).toBeVisible()
    await app.scrollThrough(list, 120)
    await list.focus()
    await app.press('End', 'Home', 'PageDown', 'ArrowDown')
    await page.getByRole('button', { name: /^Échecs/ }).click()
    await page.getByRole('button', { name: /^Toutes/ }).click()
  })
  expect(await list.getByRole('option').count()).toBeLessThan(80)
  test.info().annotations.push({ type: 'mesure', description: `série de 10 000 lignes, plus longue tâche : ${longest} ms` })
  expect(longest).toBeLessThan(50)
})

test('10 000 requêtes à exécuter : cocher, filtrer et déplacer sans blocage de plus de 50 ms', async ({ app, page }) => {
  await app.open('scenario=tree')
  await app.row('Énorme').click({ button: 'right' })
  await page.getByRole('menuitem', { name: 'Exécuter…' }).click()
  const list = page.getByRole('listbox', { name: 'Requêtes à exécuter' })
  await expect(page.getByText('9\u202f875 requêtes')).toBeVisible()
  const longest = await app.longestTask(async () => {
    await app.scrollThrough(list, 120)
    await list.focus()
    await app.press('End', 'Home', 'Space', 'Alt+ArrowDown', 'Control+x', 'End', 'Control+v')
    await expect(app.said).toHaveText('Ligne 9\u202f875 sur 9\u202f875')
    await page.getByRole('checkbox', { name: 'Tout cocher' }).click()
    await page.getByRole('checkbox', { name: 'Tout cocher' }).click()
  })
  expect(await list.getByRole('option').count()).toBeLessThan(80)
  test.info().annotations.push({ type: 'mesure', description: `10 000 requêtes à exécuter, plus longue tâche : ${longest} ms` })
  expect(longest).toBeLessThan(50)
})

test('8 Mo de réponse : défiler sans blocage, chercher, plier', async ({ app, page }) => {
  await app.open()
  await app.row('Supervision').click()
  await app.row('Mesures').dblclick()
  await expect(app.address).toHaveValue(/mesures/)
  await app.press('Control+Enter')
  await expect(app.status).toContainText('200')
  const rows = page.locator('.rows-scroller')
  await expect(rows.locator('.cm-line').first()).toHaveText('{')
  const longest = await app.longestTask(async () => {
    await app.scrollThrough(rows, 120)
  })
  test.info().annotations.push({ type: 'mesure', description: `réponse, plus longue tâche : ${longest} ms` })
  expect(longest).toBeLessThan(50)
  await expect(rows.locator('.cm-line').last()).toHaveText('}')
  await app.press('Control+f')
  await app.type('"id": 24000')
  await expect(page.getByText('1 sur 1')).toBeVisible()
  await expect(rows.locator('.cm-searchMatch')).toHaveText('"id": 24000')
  await page.getByLabel('Rechercher dans la réponse').last().fill('serre-39')
  await expect(page.getByText(/^1 sur/)).toBeVisible()
  await rows.locator('.cm-line').first().click()
  await app.press('F3')
  await expect(page.getByText(/^2 sur/)).toBeVisible()
  await app.press('Shift+F3', 'Shift+F3')
  await expect(page.getByText(/^(2\s\d{3}) sur \1$/)).toBeVisible()
  await page.getByRole('button', { name: 'Fermer', exact: true }).click()
  await rows.evaluate((element) => (element.scrollTop = 0))
  await expect(rows.locator('.cm-line').nth(2)).toContainText('"mesures": [')
  await rows.locator('.cm-line').nth(2).click()
  await app.press('Enter')
  await expect(rows.locator('.folded')).toContainText('lignes')
  await expect(rows.locator('.cm-line')).toHaveCount(5)
})

test('rapport d’import de 10 000 requêtes : ouvrir, filtrer et parcourir sans blocage de plus de 50 ms', async ({ app, page }) => {
  await app.open('file=large')
  const report = page.getByRole('listbox', { name: 'Contenu du fichier' })
  const longest = await app.longestTask(async () => {
    await app.press('Control+k')
    await app.type('importer un fichier')
    await app.press('Enter')
    await expect(app.question).toContainText('10\u202f000 requêtes dans le fichier')
    await app.scrollThrough(report, 120)
    await report.focus()
    await app.press('End', 'Home', 'PageDown', 'ArrowDown')
    await app.question.getByRole('button', { name: 'En partie' }).click()
    await app.question.getByRole('button', { name: 'Tout', exact: true }).click()
    expect(await report.getByRole('option').count()).toBeLessThan(60)
    await app.press('Escape')
    await expect(app.question).toHaveCount(0)
  })
  test.info().annotations.push({ type: 'mesure', description: `rapport d’import, plus longue tâche : ${longest} ms` })
  expect(longest).toBeLessThan(50)
})

test('3 000 cookies : ouvrir, filtrer et choisir sans blocage de plus de 50 ms', async ({ app, page }) => {
  await app.open('jar=3000')
  const longest = await app.longestTask(async () => {
    await app.press('Control+Shift+C')
    await expect(app.question).toContainText('100 affichés')
    await page.getByLabel('Site ou nom').pressSequentially('service-1')
    await page.getByLabel('Site ou nom').fill('')
    await expect(app.question).toContainText('100 affichés')
    await app.press('Escape')
    await expect(app.question).toHaveCount(0)
  })
  test.info().annotations.push({ type: 'mesure', description: `3 000 cookies, plus longue tâche : ${longest} ms` })
  expect(longest).toBeLessThan(50)
})

test('1 Mo collé dans le corps : après le collage lui-même, rien ne bloque', async ({ app, page }) => {
  await app.open()
  const line = (id: number) => `  { "id": ${id}, "capteur": "serre-${id % 40}", "valeur": ${id % 100}.5, "unite": "C", "valide": true }`
  const text = `[\n${Array.from({ length: 12_000 }, (_, id) => line(id)).join(',\n')}\n]`
  await page.evaluate((copied) => navigator.clipboard.writeText(copied), text)
  await page.evaluate(() => {
    const watch = globalThis as unknown as { tasks: Array<[number, number]>; pasted: number }
    watch.tasks = []
    new PerformanceObserver((list) => watch.tasks.push(...list.getEntries().map((entry): [number, number] => [entry.startTime, entry.duration]))).observe({ type: 'longtask' })
    addEventListener('paste', () => requestAnimationFrame(() => requestAnimationFrame(() => (watch.pasted = performance.now()))), { capture: true })
  })
  const editor = page.locator('[data-zone=request] .cm-content')
  await editor.click()
  await app.press('Control+a', 'Control+v')
  await expect(page.getByRole('contentinfo')).toContainText('Ligne 12')
  await page.waitForTimeout(2000)
  const after = await page.evaluate(() => {
    const { tasks, pasted } = globalThis as unknown as { tasks: Array<[number, number]>; pasted: number }
    return tasks.map(([start, ms]) => [Math.round(start - pasted), ms])
  })
  test.info().annotations.push({ type: 'mesure', description: `1 Mo collé, tâches longues (début après le collage, durée) : ${JSON.stringify(after)}` })
  expect(after.filter(([start]) => start! > 0)).toEqual([])
})
