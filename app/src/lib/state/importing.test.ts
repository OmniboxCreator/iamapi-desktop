import { describe, expect, test, vi } from 'vitest'
import type { Collection, ImportPlan, ImportResult, RequestFile, TreeNode } from '../api'
import { startImport } from './importing.svelte'
import { collection, failure, openWith, pending, request, settled } from './testing'

const plan = (id: string, more: Partial<ImportPlan> = {}): ImportPlan => ({ id, kind: 'postmanCollection', name: 'Achats', requests: 1, secrets: [], lines: [{ source: 'A', request: true, status: 'converted', target: 'Achats/A.yml', renamed: false, reasons: [] }], ...more })
const result = (id = 'c'): ImportResult => ({ collection: id, lines: plan('1').lines })
const HERE = { collection: 'c', parent: 'Clients' }

async function opened(commands: Parameters<typeof openWith>[1] = {}, to: { collection: string | null; parent: string } = HERE, docs = [request('a')]) {
  const window = await openWith(docs, { importPick: () => plan('1'), importApply: () => result(), ...commands })
  await startImport(window.ws, to)
  return { ...window, importing: window.ws.sheet?.kind === 'import' ? window.ws.sheet.importing : null }
}

test('renoncer dans le dialogue du système n’ouvre rien', async () => {
  const { ws, last } = await opened({ importPick: () => null })
  expect(last('importPick')).toEqual(HERE)
  expect(ws.sheet).toBeNull()
})

test('changer de nom ou de destination refait le plan, chacun à partir du précédent ; seul le dernier demandé compte', async () => {
  const first = pending<ImportPlan>()
  const answers = [first.promise, plan('3', { name: 'Achats 2027' })]
  const { importing, calls } = await opened({ importPlace: () => answers.shift() })
  importing!.name = 'Achats 2027'
  void importing!.place()
  await settled()
  void importing!.place({ collection: 'c', parent: '' })
  const placing = importing!.place({ collection: null, parent: '' })
  first.resolve(plan('2'))
  await placing
  const asked = calls.filter(([name]) => name === 'importPlace').map(([, args]) => args)
  expect(asked).toEqual([{ plan: '1', ...HERE, name: 'Achats 2027' }, { plan: '2', collection: null, parent: '', name: 'Achats 2027' }])
  expect(importing!.plan.id).toBe('3')
})

test('une destination refusée n’importe pas à l’ancienne', async () => {
  let answer: () => unknown = () => Promise.reject(failure('store.unreachable'))
  const { importing, names, last } = await opened({ importPlace: () => answer() })
  await importing!.place({ collection: null, parent: '' })
  await importing!.apply()
  expect(importing!.failure?.code).toBe('store.unreachable')
  expect(names()).not.toContain('importApply')
  answer = () => plan('2')
  await importing!.apply()
  expect(last('importApply')).toEqual({ plan: '2' })
})

test('importer attend le plan du nom qui vient d’être tapé', async () => {
  const placed = pending<ImportPlan>()
  const { ws, importing, names, last } = await opened({ importPlace: () => placed.promise })
  importing!.name = 'Autre'
  const applying = importing!.apply()
  await vi.waitFor(() => expect(names()).toContain('importPlace'))
  expect(last('importPlace')).toMatchObject({ plan: '1', name: 'Autre' })
  expect(names()).not.toContain('importApply')
  placed.resolve(plan('2', { name: 'Autre' }))
  await applying
  expect(last('importApply')).toEqual({ plan: '2' })
  expect(ws.lastImport).toBe(importing)
})

test('un refus garde le plan et le dialogue ; renoncer au choix du dossier aussi', async () => {
  let answer: () => unknown = () => Promise.reject(failure('secrets.no_key'))
  const { ws, importing } = await opened({ importApply: () => answer() })
  await importing!.apply()
  expect(importing!.failure?.code).toBe('secrets.no_key')
  expect(ws.sheet?.kind).toBe('import')
  answer = () => null
  await importing!.apply()
  expect([importing!.failure, importing!.result]).toEqual([null, null])
  answer = () => result()
  await importing!.apply()
  expect(importing!.result?.lines).toHaveLength(1)
})

test('annulé pendant qu’il s’écrit : le plan reste ; fini de justesse, il s’annule comme un autre', async () => {
  for (const isLate of [false, true]) {
    const written = pending<ImportResult>()
    const { ws, importing, emit, last } = await opened({ importApply: () => written.promise, importUndo: () => [] })
    const applying = importing!.apply()
    await importing!.stop()
    expect(last('importUndo')).toBeUndefined()
    await settled()
    emit({ type: 'importProgress', plan: 'autre', written: 1, total: 9 })
    expect(importing!.progress).toBeNull()
    emit({ type: 'importProgress', plan: '1', written: 3, total: 9 })
    expect(importing!.progress).toEqual({ written: 3, total: 9 })
    const stopping = importing!.stop()
    if (isLate) written.resolve(result())
    else written.reject(failure('ui.cancelled'))
    await Promise.all([applying, stopping])
    expect(last('importUndo')).toEqual({ plan: '1' })
    emit({ type: 'importProgress', plan: '1', written: 9, total: 9 })
    expect([importing!.failure, importing!.progress, importing!.isBusy]).toEqual([null, null, false])
    expect(ws.sheet === null).toBe(isLate)
    expect(ws.lastImport).toBeNull()
    expect(ws.dialogs.message?.text).toBe('Import annulé')
  }
})

test('un nom vide ne part pas', async () => {
  const { importing, names } = await opened()
  importing!.name = '  '
  await importing!.apply()
  expect(names()).not.toContain('importApply')
})

test('annuler ferme les onglets des fichiers retirés, garde ceux qui ont changé, et le dit', async () => {
  const lines = ['A', 'B'].map((name) => ({ source: name, request: true, status: 'converted' as const, target: `Achats/${name}.yml`, renamed: false, reasons: [] }))
  const docs = [request('a', { path: 'Achats/A.yml' }), request('b', { path: 'Achats/B.yml' }), request('c', { path: 'Clients/c.yml' })]
  const { ws, importing } = await opened({ importApply: () => ({ collection: 'c', lines }), importUndo: () => ['Achats/B.yml'] }, HERE, docs)
  await importing!.apply()
  await importing!.undo()
  expect(ws.tabs.list.map((tab) => tab.doc)).toEqual(['b', 'c'])
  expect(importing!.kept).toEqual(['Achats/B.yml'])
  expect(ws.lastImport).toBeNull()
  expect(ws.sheet?.kind).toBe('import')
})

test('les frappes en attente partent avant d’annuler : elles comptent comme une modification', async () => {
  const { ws, importing, names } = await opened({ importUndo: () => ['Clients/a.yml'] })
  await importing!.apply()
  ws.documents.editValue<RequestFile>(ws.doc!, (file) => ({ ...file, http: { ...file.http, url: '/neuf' } }))
  await importing!.undo()
  expect(names().filter((name) => name === 'docDraft' || name === 'importUndo')).toEqual(['docDraft', 'importUndo'])
})

test('annuler retire la collection que l’import avait créée, sauf s’il y reste quelque chose', async () => {
  const created: Collection = { ...collection, id: 'neuve', name: 'Achats', environments: [], environment: null }
  for (const kept of [[], ['A.yml']]) {
    const window = await opened({ importApply: () => result('neuve'), importUndo: () => kept }, { collection: null, parent: '' })
    window.emit({ type: 'collectionChanged', collection: created })
    await window.importing!.apply()
    await window.importing!.undo()
    expect(window.ws.collections.some(({ id }) => id === 'neuve')).toBe(kept.length > 0)
    expect(window.ws.sheet === null).toBe(kept.length === 0)
  }
})

describe('sans destination demandée', () => {
  const commands = (kind: ImportPlan['kind']) => ({ importPick: () => plan('1', { kind }), importPlace: () => plan('2', { kind }) })
  const chosen = (ws: Awaited<ReturnType<typeof openWith>>['ws']) => (ws.sheet?.kind === 'import' ? ws.sheet.importing : null)

  test('un environnement va dans la collection affichée, une collection reste à part', async () => {
    const shown = await openWith([request('a')], commands('postmanEnvironment'))
    await startImport(shown.ws)
    expect(shown.last('importPlace')).toMatchObject({ plan: '1', collection: 'c', parent: '' })
    expect(chosen(shown.ws)).toMatchObject({ to: { collection: 'c' }, plan: { id: '2' } })
    const whole = await openWith([request('a')], commands('postmanCollection'))
    await startImport(whole.ws)
    expect(whole.names()).not.toContain('importPlace')
    expect(chosen(whole.ws)?.to.collection).toBeNull()
  })

  test('à l’accueil, ou devant une requête sans collection, rien n’est supposé', async () => {
    for (const docs of [[], [request('s', { collection: null, path: null })]]) {
      const { ws, names } = await openWith(docs, commands('postmanEnvironment'))
      await startImport(ws)
      expect(names()).not.toContain('importPlace')
      expect(chosen(ws)?.to.collection).toBeNull()
    }
  })
})

test('annuler ferme aussi l’onglet d’une requête importée puis rangée ailleurs, et aucun autre', async () => {
  const node = (path: string): TreeNode => ({ path, depth: 1, name: path, kind: 'http', method: 'GET', address: '', failure: null })
  const world = { files: ['Clients/a.yml', 'Paiements/A.yml'] }
  // « disparu » n'était déjà plus là : son brouillon est tout ce qui en reste.
  const docs = [request('a'), request('A', { path: 'Paiements/A.yml' }), request('x', { path: 'Clients/disparu.yml', state: 'deleted' })]
  const { ws, importing } = await opened({ collectionTree: () => world.files.map(node), importUndo: () => ((world.files = ['Clients/a.yml']), []) }, HERE, docs)
  await importing!.apply()
  await importing!.undo()
  expect(ws.tabs.list.map((tab) => tab.doc)).toEqual(['a', 'x'])
})

test('la fin d’un import se dit aussi quand son rapport est à l’écran', async () => {
  const { ws, importing } = await opened()
  await importing!.apply()
  expect(ws.dialogs.announcement.text).toBe('Import terminé')
  expect(ws.dialogs.message).toBeNull()
})
