import { expect, test } from 'vitest'
import type { AppEvent, SeriesEntry, SeriesOrder } from '../types'
import { Core } from './core'
import { documentCommands } from './files'
import { sendCommands } from './requests'
import { seriesCommands } from './series'

const ORDER: SeriesOrder = { items: [], iterations: 1, data: false, delay: 0, lanes: 1, bail: false, failOnStatus: false, scripts: true }

/** Le faux cœur ouvert sur ce dossier, scripts permis. */
async function open(path: string, query = '', collection = 'boutique') {
  const core = new Core(new URLSearchParams(`scenario=series&speed=1000&${query}`))
  for (const { id } of core.world.collections) core.world.scripts.set(id, 'on')
  const api = { ...documentCommands(core), ...sendCommands(core), ...seriesCommands(core) }
  const events: Array<AppEvent> = []
  core.world.emit = (event) => events.push(event)
  const { id: doc } = await api.docOpen({ collection, path })
  const { items, aside } = await api.seriesItems({ doc })
  const start = (order: Partial<SeriesOrder> = {}, send = 's') =>
    api.seriesStart({ doc, environment: 'environments/Recette.yml', send, order: { ...ORDER, items: items.map((item) => item.path), ...order } })
  const entries = () => events.flatMap((event): Array<SeriesEntry> => (event.type === 'seriesEntry' ? [event.entry] : []))
  return { core, api, doc, items, aside, start, entries, events }
}
const told = (entries: Array<SeriesEntry>) => entries.map(({ name, outcome, status }) => `${name} ${outcome} ${status}`)

test('ordre de l’arbre, sous-dossiers compris, étiquettes des dossiers après les siennes', async () => {
  const { items } = await open('')
  expect(items.map(({ name }) => name).slice(0, 5)).toEqual(['Lister les clients', 'Créer un client', 'Modifier un client', 'Retrouver une archive', expect.stringMatching(/^Rapprocher/)])
  expect(items[0]).toMatchObject({ tags: ['smoke', 'clients'], tested: true, scripted: true, method: 'GET', failure: null })
  expect(items[2]).toMatchObject({ tags: ['clients'], tested: false, scripted: false })
  // Un script sans test ne joue pas non plus sans accord.
  expect(items.find(({ name }) => name === 'Attendre le virement')).toMatchObject({ tested: false, scripted: true })
})

test('une page et un script seuls sont nommés à part, et ne jouent pas', async () => {
  const { items, aside, start } = await open('Tableaux', '', 'supervision')
  expect(items.map(({ name }) => name)).toEqual(['Lire les mesures'])
  expect(aside).toEqual(['Tableaux/Tableau de bord.yml', 'Tableaux/Outils communs.yml'])
  expect(await start()).toMatchObject({ passed: 1, success: true })
  expect((await open('')).aside).toEqual([])
})

test('chaque requête part vers le faux serveur : vérifications, saut, échec de réseau, 404 que rien ne vérifie', async () => {
  const { start, entries, api, doc } = await open('')
  const summary = await start()
  expect(told(entries()).slice(3)).toEqual([
    'Retrouver une archive passed 404', expect.stringMatching(/^Rapprocher.* passed 200$/), 'Lister les factures passed 200', 'Télécharger le PDF passed 200',
    'Rembourser failed 200', 'Attendre le virement skipped null', 'Joindre la banque failed null',
  ])
  expect(summary).toMatchObject({ passed: 7, failed: 2, skipped: 1, notRun: 0, unchecked: 1, success: false, stop: null })
  const refund = entries().find(({ name }) => name === 'Rembourser')!
  expect(refund.checks.at(-1)).toEqual({ name: 'res.body.statut eq refuse', failure: 'AssertionError: expected accepte to equal refuse' })
  expect(await api.seriesExchange({ doc, rank: refund.rank })).toMatchObject({ status: 200, method: 'POST', checks: refund.checks })
  expect(entries().at(-1)).toMatchObject({ kept: false, address: 'https://banque.invalid/etat', error: expect.stringContaining('banque.invalid') })
})

test('une ligne de données par itération', async () => {
  const { api, doc, start, entries } = await open('Clients')
  expect(await api.seriesDataPick({ doc })).toMatchObject({ name: 'clients.csv', rows: 3, columns: ['nom', 'courriel', 'remise'] })
  const items = ['Clients/Créer un client.yml']
  await start({ items, data: true })
  expect(entries().map(({ iteration, status, outcome }) => [iteration, status, outcome])).toEqual([[0, 201, 'passed'], [1, 422, 'failed'], [2, 201, 'passed']])
})

test('un statut 400 ou plus ne fait échouer que si on le demande', async () => {
  const { start } = await open('Factures/Archives')
  expect(await start()).toMatchObject({ failed: 0, unchecked: 1, success: true })
  expect(await start({ failOnStatus: true })).toMatchObject({ failed: 1, unchecked: 0, success: false })
})

test('une valeur demandée l’est une fois pour toute la série ; y renoncer l’arrête', async () => {
  const { start, entries, events, api } = await open('Question', '', 'supervision')
  const running = start({ iterations: 2 })
  await expect.poll(() => events.filter(({ type }) => type === 'sendQuestion')).toHaveLength(1)
  await api.sendAnswer({ send: 's', values: ['1234'] })
  expect(await running).toMatchObject({ passed: 4, success: true })
  expect(entries()[3]!.address).toContain('code=1234')
  const refused = start({}, 'autre')
  await expect.poll(() => events.filter(({ type }) => type === 'sendQuestion')).toHaveLength(2)
  await api.sendAnswer({ send: 'autre', values: null })
  expect(await refused).toMatchObject({ passed: 0, notRun: 2, stop: { type: 'cancelled' } })
})

test('ni cookie ni variable n’en reste ; annulée avant d’être connue, elle ne part pas', async () => {
  const { start, core, api, entries } = await open('Clients')
  const before = JSON.stringify([...core.world.session])
  await start()
  expect(JSON.stringify([...core.world.session])).toBe(before)
  const played = entries().length
  await api.sendCancel({ send: 'x' })
  await expect(start({}, 'x')).rejects.toMatchObject({ code: 'ui.cancelled' })
  expect(entries()).toHaveLength(played)
})

test('coffre fermé : rejetée avant que rien ne joue, pour que la question se pose', async () => {
  const { start, entries } = await open('Clients', 'vault=locked')
  await expect(start()).rejects.toMatchObject({ code: 'secrets.passphrase_required' })
  expect(entries()).toEqual([])
})
