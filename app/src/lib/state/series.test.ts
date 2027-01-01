import { expect, test, vi } from 'vitest'
import type { Doc, SeriesContent, SeriesEntry, SeriesItem, SeriesOrder, SeriesSummary } from '../api'
import { cancelSend, send } from './actions'
import { foldersOf, leaveEntry, pickData, prepareSeries, readItems, reasonOf, startSeries, stopLabel, tally, viewEntry } from './series.svelte'
import { collection, failure, later, openWith, pending, request } from './testing'

const folder: Doc = { id: 'dossier', collection: 'c', path: 'Clients', kind: 'folder', name: 'Clients', content: { type: 'value', value: { info: { name: 'Clients' } } }, revision: 1, base: 'v1', state: 'saved', issues: [] }
const item = (name: string, tags: Array<string> = []): SeriesItem => ({ path: `Clients/${name}.yml`, name, method: 'GET', tags, tested: false, scripted: false, failure: null })
const content = (items: Array<SeriesItem>): SeriesContent => ({ items, aside: [] })
const entry = (rank: number, more: Partial<SeriesEntry> = {}): SeriesEntry => ({ rank, iteration: 0, path: 'Clients/a.yml', name: 'a', outcome: 'passed', method: 'GET', address: 'http://x/', status: 200, duration: 1, size: 0, checks: [], journal: [], error: null, kept: true, ...more })
const SUMMARY: SeriesSummary = { passed: 1, failed: 0, skipped: 0, notRun: 0, unchecked: 0, duration: 5, success: true, stop: null }

/** Fenêtre ouverte sur un dossier de trois requêtes, la fin de sa série tenue par l'essai. */
async function opened(commands: Parameters<typeof openWith>[1] = {}, docs = [folder]) {
  const end = pending<SeriesSummary>()
  const window = await openWith(docs, { seriesItems: () => content(['a', 'b', 'c'].map((name) => item(name, name === 'c' ? ['lent'] : []))), seriesStart: () => end.promise, ...commands })
  const { ws, doc, last } = window
  ws.requestTab = 'run'
  const series = ws.series.open(doc.id)
  const started = () => last('seriesStart') as unknown as { send: string; environment: string; order: SeriesOrder }
  return { ...window, end, series, started }
}
const names = (paths: Array<string>) => paths.map((path) => path.replace(/^Clients\/|\.yml$/g, '')).join('')

test('ce qui est coché part, dans l’ordre choisi, avec les frappes en cours et l’environnement affiché', async () => {
  const { ws, doc, series, started, names: calls, end } = await opened()
  await readItems(ws, doc)
  series.move('Clients/c.yml', 'Clients/a.yml', 'before')
  series.off.add('Clients/b.yml')
  series.numbers.iterations = '3'
  series.bail = true
  ws.documents.editValue(doc, (file) => ({ ...file, x: 1 }))
  const playing = startSeries(ws, doc)
  await later(0)
  expect(names(started().order.items)).toBe('ca')
  expect(started()).toMatchObject({ environment: collection.environment, order: { iterations: 3, data: false, delay: 0, lanes: 1, bail: true, failOnStatus: false, scripts: false } })
  expect(calls().filter((name) => ['docDraft', 'seriesStart'].includes(name))).toEqual(['docDraft', 'seriesStart'])
  expect(series.run!.total).toBe(6)
  // Une à la fois : un second geste ne fait rien.
  await startSeries(ws, doc)
  expect(calls().filter((name) => name === 'seriesStart')).toHaveLength(1)
  end.resolve(SUMMARY)
  await playing
  expect(series.isRunning).toBe(false)
})

test('les résultats arrivent pendant la série ; ceux d’une autre s’ignorent, et un retardataire se prend encore', async () => {
  const { ws, doc, series, started, emit, end } = await opened()
  const playing = startSeries(ws, doc)
  await later(0)
  const { send: id } = started()
  emit({ type: 'seriesEntry', send: 'autre', entry: entry(0) })
  emit({ type: 'seriesEntry', send: id, entry: entry(0) })
  emit({ type: 'seriesEntry', send: id, entry: entry(1, { outcome: 'failed', checks: [{ name: 'res.status', failure: 'attendu 200\nligne 2' }] }) })
  emit({ type: 'seriesEntry', send: id, entry: entry(2, { status: 404 }) })
  const run = series.run!
  await vi.waitFor(() => expect(run.done).toBe(3))
  expect(run.counts).toMatchObject({ passed: 2, failed: 1 })
  expect([run.lines('all'), run.lines('failed'), run.lines('unchecked')].map(({ count }) => count)).toEqual([3, 1, 1])
  end.resolve({ ...SUMMARY, notRun: 40, success: false })
  await playing
  // Les itérations jamais commencées ne sont que comptées.
  expect(run.counts.notRun).toBe(40)
  emit({ type: 'seriesEntry', send: id, entry: entry(3) })
  await vi.waitFor(() => expect(run.lines('all').count).toBe(4))
})

test('de front, les itérations mêlées se lisent dans l’ordre une fois finies', async () => {
  const { ws, doc, series, started, emit, end } = await opened()
  series.numbers.lanes = '2'
  const playing = startSeries(ws, doc)
  await later(0)
  for (const [rank, iteration] of [0, 1, 0, 1].entries()) emit({ type: 'seriesEntry', send: started().send, entry: entry(rank, { iteration }) })
  end.resolve(SUMMARY)
  await playing
  expect(series.run!.lines('all').source.list.map(({ entry: { rank } }) => rank)).toEqual([0, 2, 1, 3])
})

test('une itération finie pendant que le navigateur attend pour une autre ne retire pas l’adresse à copier', async () => {
  const { ws, doc, series, started, emit, end } = await opened()
  series.numbers.lanes = '2'
  const playing = startSeries(ws, doc)
  await later(0)
  const [{ send }, run] = [started(), series.run!]
  // Tant que Rust pose ses questions, aucun temps ne se compte.
  expect(run.startedAt).toBeNull()
  emit({ type: 'sendProgress', send, phase: 'send', at: 0 })
  expect(run.startedAt).not.toBeNull()
  emit({ type: 'sendProgress', send, phase: 'authorize', at: 1 })
  emit({ type: 'seriesEntry', send, entry: entry(0) })
  expect(run.isBrowsing).toBe(true)
  emit({ type: 'sendProgress', send, phase: 'token', at: 2 })
  expect(run.isBrowsing).toBe(false)
  emit({ type: 'sendProgress', send, phase: 'authorize', at: 3 })
  expect(stopLabel(run)).toBe('Arrêter')
  void cancelSend(ws)
  expect(stopLabel(run)).toBe('Arrêt…')
  end.resolve(SUMMARY)
  await playing
  expect(run.isBrowsing).toBe(false)
})

test('« Exécuter… » sur un dossier ouvert en texte dit d’en sortir', async () => {
  const text: Doc = { ...folder, content: { type: 'text', text: 'info: [' } as Doc['content'] }
  const { ws } = await opened({ docOpen: () => text }, [text])
  ws.requestTab = 'params'
  await prepareSeries(ws, 'c', 'Clients')
  expect(ws.requestTab).toBe('params')
  expect(ws.dialogs.announcement.text).toBe('Revenez au formulaire pour exécuter ces requêtes.')
})

test('Ctrl+Entrée mène au volet avant de lancer ; Échap ferme un détail avant d’arrêter', async () => {
  const { ws, doc, series, started, last, end, names: calls } = await opened()
  vi.stubGlobal('document', { getElementById: () => null })
  ws.requestTab = 'headers'
  await send(ws)
  expect(ws.requestTab).toBe('run')
  expect(calls()).not.toContain('seriesStart')
  const playing = send(ws)
  await later(5)
  const run = series.run!
  await viewEntry(ws, doc, run, entry(0, { kept: false }))
  await cancelSend(ws)
  expect(run.viewed).toBeNull()
  expect(calls()).not.toContain('sendCancel')
  await cancelSend(ws)
  expect(last('sendCancel')).toEqual({ send: started().send })
  end.resolve({ ...SUMMARY, stop: { type: 'cancelled' } })
  await playing
  vi.unstubAllGlobals()
})

test('fermer l’onglet arrête la série et l’oublie, sans rien annoncer', async () => {
  const { ws, doc, started, last, end } = await opened()
  const playing = startSeries(ws, doc)
  await later(0)
  await ws.close(doc.id)
  expect(last('sendCancel')).toEqual({ send: started().send })
  expect(ws.series.of(doc.id).run).toBeNull()
  const said = ws.dialogs.announcement.text
  end.resolve(SUMMARY)
  await playing
  expect(ws.dialogs.announcement.text).toBe(said)
})

test('onglet fermé pendant que la liste se lit : rien ne part', async () => {
  const slow = pending<SeriesContent>()
  const { ws, doc, names: calls } = await opened({ seriesItems: () => slow.promise })
  const playing = startSeries(ws, doc)
  await later(0)
  await ws.close(doc.id)
  slow.resolve(content([item('a')]))
  await playing
  expect(calls()).not.toContain('seriesStart')
})

test('refusée, elle le dit à la place du bilan ; rien de coché, elle ne part pas', async () => {
  const { ws, doc, series, names: calls } = await opened({ seriesStart: () => Promise.reject(failure('ui.environment_changed')) })
  await startSeries(ws, doc)
  expect(series.run!.failure).toMatchObject({ code: 'ui.environment_changed' })
  expect(series.isRunning).toBe(false)
  series.check(series.shown, false)
  await startSeries(ws, doc)
  expect(calls().filter((name) => name === 'seriesStart')).toHaveLength(1)
})

test('un nombre hors des bornes ouvre les options au lieu de partir', async () => {
  const { ws, doc, series, names: calls } = await opened()
  vi.stubGlobal('document', { getElementById: () => null })
  series.numbers.lanes = '21'
  await startSeries(ws, doc)
  expect(series.isOpen).toBe(true)
  expect(ws.dialogs.message).toMatchObject({ isFailure: true })
  expect(calls()).not.toContain('seriesStart')
  vi.unstubAllGlobals()
})

test('avec un fichier de données, ses lignes font les itérations ; illisible, il le dit et l’ancien reste', async () => {
  const data = { name: 'clients.csv', rows: 4, columns: ['nom'], sample: [['A']] }
  let given: () => unknown = () => data
  const { ws, doc, series, started, end } = await opened({ seriesDataPick: () => given() })
  await pickData(ws, doc)
  // Hors des bornes, mais caché : il n'empêche rien.
  series.numbers.iterations = ''
  const playing = startSeries(ws, doc)
  await later(0)
  expect(started().order).toMatchObject({ data: true })
  expect(series.run!.total).toBe(12)
  end.resolve(SUMMARY)
  await playing
  given = () => Promise.reject(failure('convert.syntax'))
  await pickData(ws, doc)
  expect(series.data).toBe(data)
  expect(series.dataFailure).toMatchObject({ code: 'convert.syntax' })
  given = () => null
  await pickData(ws, doc)
  expect(series).toMatchObject({ data, dataFailure: null })
})

test('l’arbre relu : une étiquette disparue quitte le filtre ; une requête renommée garde sa case et son rang', async () => {
  let items = [item('a'), item('b', ['smoke'])]
  const { ws, doc, series } = await opened({ seriesItems: () => content(items) })
  await readItems(ws, doc)
  series.toggleTag('smoke', 'tags')
  expect(names(series.chosen.map(({ path }) => path))).toBe('b')
  series.toggleTag('smoke', 'without')
  expect(series.filter).toMatchObject({ tags: [], without: ['smoke'] })
  series.move('Clients/b.yml', 'Clients/a.yml', 'before')
  series.off.add('Clients/b.yml')
  items = [item('a'), item('z')]
  ws.series.relocate([doc.id], 'Clients/b.yml', 'Clients/z.yml')
  await readItems(ws, doc)
  expect(series.filter.without).toEqual([])
  expect(names(series.sorted.map(({ path }) => path))).toBe('za')
  expect(names(series.chosen.map(({ path }) => path))).toBe('a')
})

test('deux lectures croisées : la dernière demandée compte', async () => {
  const slow = pending<SeriesContent>()
  const answers = [() => slow.promise, () => content([item('b')])]
  const { ws, doc, series } = await opened({ seriesItems: () => answers.shift()!() })
  const first = readItems(ws, doc)
  await later(0)
  await readItems(ws, doc)
  slow.resolve(content([item('a')]))
  await first
  expect(names(series.sorted.map(({ path }) => path))).toBe('b')
})

test('revenir à l’ordre de l’arbre efface l’ordre choisi', async () => {
  const { ws, doc, series } = await opened()
  await readItems(ws, doc)
  series.move('Clients/a.yml', 'Clients/b.yml', 'after')
  expect(series.order).not.toBeNull()
  series.move('Clients/a.yml', 'Clients/b.yml', 'before')
  expect(series.order).toBeNull()
})

test('le détail d’une réponse plus gardée se lit sans la demander ; une autre choisie depuis ne se fait pas remplacer', async () => {
  const slow = pending<unknown>()
  const { ws, doc, series, end, names: calls } = await opened({ seriesExchange: ({ rank }: { rank: number }) => (rank === 0 ? slow.promise : { status: 201 }) } as never)
  const playing = startSeries(ws, doc)
  await later(0)
  const run = series.run!
  const first = viewEntry(ws, doc, run, entry(0))
  await viewEntry(ws, doc, run, entry(1))
  slow.resolve({ status: 200 })
  await first
  expect(run.viewed).toMatchObject({ entry: { rank: 1 }, exchange: { status: 201 } })
  const asked = calls().filter((name) => name === 'seriesExchange').length
  await viewEntry(ws, doc, run, entry(2, { kept: false }))
  expect(run.viewed!.exchange).toBeNull()
  expect(calls().filter((name) => name === 'seriesExchange')).toHaveLength(asked)
  vi.stubGlobal('document', { getElementById: () => null })
  await leaveEntry(run)
  vi.unstubAllGlobals()
  end.resolve(SUMMARY)
  await playing
})

test('un échec se lit sur sa ligne : son premier test, sinon sa raison, sinon son statut', () => {
  const checks = [{ name: 'a', failure: null }, { name: 'b', failure: 'attendu 1\nligne 2' }]
  expect(reasonOf(entry(0, { outcome: 'failed', checks, error: 'autre' }))).toBe('b\u00a0: attendu 1')
  expect(reasonOf(entry(0, { outcome: 'failed', error: 'Hôte introuvable\nScript du dossier' }))).toBe('Hôte introuvable')
  expect(reasonOf(entry(0, { outcome: 'failed', status: 500 }))).toBe('Statut 500')
  expect(reasonOf(entry(0, { status: 404 }))).toBe('Statut 404, qu’aucun test ne vérifie')
  expect(reasonOf(entry(0))).toBe('')
  expect(tally({ passed: 0, failed: 0, skipped: 0, notRun: 0 })).toEqual(['0 réussie'])
  expect(tally({ passed: 0, failed: 2, skipped: 1, notRun: 0 })).toEqual(['2 en échec', '1 sautée'])
})

test('les dossiers se nomment à partir du document, comme à l’écran', async () => {
  const node = (path: string, name: string) => ({ path, name, depth: path.split('/').length, kind: 'folder', method: '', address: '', failure: null })
  const { ws, doc } = await opened({ collectionTree: () => [node('Clients', 'Clients'), node('Clients/vip', 'Clients importants')] } as never, [folder, request('a')])
  await ws.loadTree('c')
  const folderOf = foldersOf(ws, doc)
  expect(folderOf('Clients/a.yml')).toBe('')
  expect(folderOf('Clients/vip/b.yml')).toBe('Clients importants')
})
