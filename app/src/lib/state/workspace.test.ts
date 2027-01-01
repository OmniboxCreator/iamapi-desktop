import { afterEach, expect, test, vi } from 'vitest'
import type { Doc, RequestFile } from '../api'
import { hold } from './held.svelte'
import { failure, later, openWith, pending, request, settled } from './testing'

afterEach(() => void vi.useRealTimers())
const setUrl = (ws: Awaited<ReturnType<typeof openWith>>['ws'], url: string) =>
  ws.documents.editValue<RequestFile>(ws.doc!, (file) => ({ ...file, http: { ...file.http, url } }))

test('fermer un document modifié demande ; ce qui est tapé pendant l’enregistrement n’est pas perdu', async () => {
  const saving = pending<Doc>()
  const { ws, names } = await openWith([request('a')], { docSave: () => saving.promise })
  setUrl(ws, '/a')
  const closing = ws.close('a')
  await vi.waitFor(() => expect(ws.dialogs.question).not.toBeNull())
  ws.dialogs.answer('save')
  await vi.waitFor(() => expect(names()).toContain('docSave'))
  setUrl(ws, '/aPERDU')
  saving.resolve(request('a', { revision: 2 }, { url: '/a' }))
  expect(await closing).toBe(false)
  expect(ws.doc?.isModified).toBe(true)
  expect(ws.tabs.has('a')).toBe(true)
})

test('une requête jamais touchée se ferme sans question', async () => {
  const { ws } = await openWith([request('a', { path: null, state: 'saved' })])
  expect(ws.unsaved).toEqual([])
  expect(await ws.close('a')).toBe(true)
})

test('enregistrer pendant un conflit le dit, et n’annonce pas un succès', async () => {
  const { ws } = await openWith([request('a')], { docSave: () => request('a', { state: 'conflict', revision: 2 }) })
  setUrl(ws, '/a')
  expect(await ws.save(ws.doc!)).toBe(false)
  expect(ws.dialogs.message).toMatchObject({ isFailure: true, text: expect.stringContaining('Non enregistrée') })
  expect(ws.refusals).toBe(1)
})

test('une ouverture lente ne prend pas la place de ce que l’utilisateur a choisi depuis', async () => {
  const slow = pending<Doc>()
  const { ws } = await openWith([request('a')], { docOpen: ({ path }: { path: string }) => (path === 'lent.yml' ? slow.promise : request('vite', { path })) })
  const opening = ws.open('c', 'lent.yml', true)
  await ws.open('c', 'vite.yml', true)
  slow.resolve(request('lent', { path: 'lent.yml' }))
  expect(await opening).toBeNull()
  expect(ws.doc?.id).toBe('vite')
  expect(ws.tabs.list.map((tab) => tab.doc)).toEqual(['a', 'vite'])
})

test('demandée pour rester, elle s’ouvre derrière', async () => {
  const slow = pending<Doc>()
  const { ws } = await openWith([request('a')], { docOpen: () => slow.promise })
  const opening = ws.open('c', 'lent.yml', false)
  await ws.activate('a')
  slow.resolve(request('lent', { path: 'lent.yml' }))
  await opening
  expect(ws.doc?.id).toBe('a')
  expect(ws.tabs.has('lent')).toBe(true)
})

test('rouverte pendant sa fermeture, une requête revient de son fichier, pas du document qui disparaît', async () => {
  const draft = pending<unknown>()
  let isClosed = false
  const { ws } = await openWith([request('a')], {
    docDraft: () => draft.promise,
    docClose: () => void (isClosed = true),
    docOpen: () => (isClosed ? request('neuf', { path: 'Clients/a.yml' }) : request('a', { state: 'draft', revision: 2 }, { url: '/abandonnee' })),
  })
  setUrl(ws, '/abandonnee')
  void ws.documents.flush('a')
  const closing = ws.discard('a')
  const opening = ws.open('c', 'Clients/a.yml', false)
  await settled()
  draft.resolve({ state: 'draft', issues: [] })
  await Promise.all([closing, opening])
  expect(ws.doc?.id).toBe('neuf')
  expect(ws.tabs.list.map((tab) => tab.doc)).toEqual(['neuf'])
})

test('la fermeture confie les frappes et range les secrets, sans attendre un coffre muet', async () => {
  vi.useFakeTimers()
  const { ws, names, emit } = await (async () => {
    const opening = openWith([request('a')])
    await vi.runAllTimersAsync()
    return opening
  })()
  setUrl(ws, '/dernier')
  let isAsked = false
  hold(ws, { doc: 'a', spot: '/jeton', label: 'Jeton', save: () => new Promise(() => (isAsked = true)) }).set('x')
  emit({ type: 'closing', rank: 1 })
  await vi.advanceTimersByTimeAsync(100)
  expect(names()).toContain('docDraft')
  expect(isAsked).toBe(true)
  await vi.advanceTimersByTimeAsync(1500)
  // Sans `appQuit`, Rust demande s'il faut fermer quand même : cette valeur ne vit qu'ici.
  expect(names().at(-1)).toBe('sessionSave')
  expect(names()).not.toContain('appQuit')
})

test('une valeur que le coffre refuse retient la fermeture ; rangée, plus rien ne la retient', async () => {
  const { ws, names, emit } = await openWith([request('a')])
  let isRefused = true
  const save = () => (isRefused ? Promise.reject(failure('secrets.no_key')) : Promise.resolve())
  const held = hold(ws, { doc: 'a', spot: '/jeton', label: 'Jeton', save })
  held.set('x')
  emit({ type: 'closing', rank: 1 })
  await vi.waitFor(() => expect(names()).toContain('sessionSave'))
  await settled()
  expect(names()).not.toContain('appQuit')
  expect(held.value).toBe('x')
  expect(ws.dialogs.message).toMatchObject({ isFailure: true, text: expect.stringContaining('Jeton') })
  isRefused = false
  emit({ type: 'closing', rank: 1 })
  await vi.waitFor(() => expect(names().at(-1)).toBe('appQuit'))
})

test('déjà dans le document, elle ne retient rien : Rust, qui la compte, pose sa question', async () => {
  const { ws, names, emit } = await openWith([request('a')])
  hold(ws, { doc: 'a', spot: '/jeton', label: 'Jeton', save: () => Promise.reject(failure('secrets.no_key')), isInDocument: () => true }).set('x')
  emit({ type: 'closing', rank: 1 })
  await vi.waitFor(() => expect(names().at(-1)).toBe('appQuit'))
})

test('une fermeture abandonnée qui finit tard répond pour elle, pas pour la suivante', async () => {
  let release = () => {}
  const slow = new Promise<void>((done) => (release = done))
  let isSlow = true
  const { ws, calls, emit } = await openWith([request('a')], { sessionSave: () => (isSlow ? ((isSlow = false), slow) : undefined) })
  emit({ type: 'closing', rank: 1 })
  await settled()
  emit({ type: 'closing', rank: 2 })
  const ranks = () => calls.filter(([name]) => name === 'appQuit').map(([, args]) => (args as { rank: number }).rank)
  await vi.waitFor(() => expect(ranks()).toEqual([2]))
  release()
  await vi.waitFor(() => expect(ranks()).toEqual([2, 1]))
  expect(ws.dialogs.message).toBeNull()
})

test('fermeture refusée par l’utilisateur : le coffre se redemande comme avant', async () => {
  let isLocked = false
  const { ws, names, emit } = await openWith([request('a')], { secretReveal: () => (isLocked ? Promise.reject(failure('secrets.passphrase_required')) : 'x') })
  emit({ type: 'closing', rank: 1 })
  await vi.waitFor(() => expect(names()).toContain('appQuit'))
  isLocked = true
  emit({ type: 'vaultChanged', vault: { type: 'locked' } })
  void ws.attempt(ws.api.secretReveal({ doc: 'a', name: 'jeton' }))
  await vi.waitFor(() => expect(ws.gate.asked.vault).not.toBeNull())
})

test('une réponse en retard ne remplace ni l’arbre ni les réglages', async () => {
  const reads = [pending<Array<unknown>>(), pending<Array<unknown>>()]
  let i = 0
  const { ws } = await openWith([], { collectionTree: () => reads[i++]!.promise })
  const [first, second] = [ws.loadTree('c'), ws.loadTree('c')]
  reads[1]!.resolve(['neuf'])
  reads[0]!.resolve(['vieux'])
  await Promise.all([first, second])
  expect(ws.trees.get('c')).toEqual(['neuf'])
})

test('deux réglages changés de suite sont gardés tous les deux', async () => {
  const { ws, last } = await openWith([], { settingsSave: async ({ settings }: { settings: unknown }) => later(5).then(() => settings) })
  await Promise.all([ws.saveSettings({ theme: 'light' }), ws.saveSettings({ zoom: 120 })])
  expect(ws.settings).toMatchObject({ theme: 'light', zoom: 120 })
  expect(last('settingsSave')).toMatchObject({ settings: { theme: 'light', zoom: 120 } })
})

test('un réglage refusé ne s’affiche pas comme pris, et le suivant ne l’emporte pas', async () => {
  let isRefused = true
  const { ws, last } = await openWith([], { settingsSave: ({ settings }: { settings: unknown }) => (isRefused ? Promise.reject(failure('ui.settings_write')) : settings) })
  await expect(ws.writeSettings({ timeoutMs: 5 }, 'mot de passe')).rejects.toMatchObject({ code: 'ui.settings_write' })
  expect(ws.settings.timeoutMs).toBe(30_000)
  isRefused = false
  await ws.saveSettings({ zoom: 120 })
  expect(last('settingsSave')).toMatchObject({ settings: { zoom: 120, timeoutMs: 30_000 }, proxyPassword: null })
})

test('un réglage changé pendant que le coffre se fait attendre reste, avec celui qui attendait', async () => {
  const saving = pending<void>()
  const { ws, last } = await openWith([], { settingsSave: async ({ settings, proxyPassword }: { settings: object; proxyPassword: string | null }) => {
    if (proxyPassword) await saving.promise
    return { ...settings, proxy: { hasPassword: true } }
  } })
  const writing = ws.writeSettings({ timeoutMs: 5 }, 'mot de passe')
  await settled()
  const zooming = ws.saveSettings({ zoom: 120 })
  saving.resolve()
  await Promise.all([writing, zooming])
  expect(ws.settings).toMatchObject({ zoom: 120, timeoutMs: 5, proxy: { hasPassword: true } })
  expect(last('settingsSave')).toMatchObject({ settings: { zoom: 120, timeoutMs: 5 } })
})

test('un rejet sans code s’affiche au lieu de disparaître', async () => {
  const { ws } = await openWith([request('a')], { docSave: () => Promise.reject('Command doc_save not found') })
  setUrl(ws, '/a')
  expect(await ws.save(ws.doc!)).toBe(false)
  expect(ws.dialogs.message?.text).toContain('Command doc_save not found')
})

test('un échec reste affiché, un message s’efface', async () => {
  vi.useFakeTimers()
  const opening = openWith([])
  await vi.runAllTimersAsync()
  const { ws } = await opening
  await ws.attempt(Promise.reject(failure('ui.clipboard')))
  await vi.advanceTimersByTimeAsync(60_000)
  expect(ws.dialogs.message?.isFailure).toBe(true)
  ws.say('ui.recent.cleared')
  await vi.advanceTimersByTimeAsync(4000)
  expect(ws.dialogs.message).toBeNull()
})

test('chaque requête retrouve son volet ; sans choix, celui qui a quelque chose à montrer', async () => {
  const { ws } = await openWith([request('a', {}, { body: { type: 'json', data: '{}' } }), request('b')])
  expect(ws.requestTab).toBe('body')
  ws.requestTab = 'headers'
  await ws.activate('b')
  expect(ws.requestTab).toBe('params')
  await ws.activate('a')
  expect(ws.requestTab).toBe('headers')
})

test('vider le corps, ici ou sur le disque, ne fait pas quitter son volet', async () => {
  const withBody = request('a', {}, { body: { type: 'json', data: '{}' } })
  const { ws, doc, emit } = await openWith([withBody])
  ws.documents.editValue<RequestFile>(doc, (file) => ({ ...file, http: { ...file.http, body: { type: 'none' } } }))
  expect(ws.requestTab).toBe('body')
  emit({ type: 'docChanged', doc: request('a', { revision: 9 }) })
  await settled()
  expect(ws.requestTab).toBe('body')
})

test('un fichier relu montre aussi ses nouvelles variables', async () => {
  const names = ['host']
  const { ws, emit } = await openWith([request('a')], { variablesList: () => names.map((name) => ({ name })) })
  expect(ws.contexts.of('a').variables?.size).toBe(1)
  names.push('magasin')
  emit({ type: 'docChanged', doc: request('a', { base: 'v2' }) })
  await vi.waitFor(() => expect(ws.contexts.of('a').variables?.size).toBe(2))
})

test('l’onglet d’un document que Rust a oublié se ferme, et l’écran dit pourquoi', async () => {
  const { ws } = await openWith([request('a'), request('b')], { docRead: ({ doc }: { doc: string }) => (doc === 'b' ? Promise.reject(failure('ui.doc_gone')) : request(doc)) })
  await ws.activate('b')
  await vi.waitFor(() => expect(ws.tabs.has('b')).toBe(false))
  expect(ws.tabs.active).toBe('a')
  expect(ws.dialogs.message).toMatchObject({ isFailure: true, text: expect.stringContaining('n’existe plus') })
})
