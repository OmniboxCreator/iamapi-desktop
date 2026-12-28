// Un coffre fermé ou une copie pas encore identifiée arrête un geste : la question se pose, puis le geste repart. Une
// lecture de fond, elle, ne demande jamais rien.

import { expect, test, vi } from 'vitest'
import type { Vault } from '../api'
import type { ImportPlan } from '../api'
import { startImport } from './importing.svelte'
import { collection, failure, openWith, pending, request, settled } from './testing'

const LOCKED: Vault = { type: 'locked' }
const reveal = { doc: 'a', name: 'jeton' }
const asked = (ws: Awaited<ReturnType<typeof openWith>>['ws'], about: 'vault' | 'collection' = 'vault') => vi.waitFor(() => expect(ws.gate.asked[about]).not.toBeNull())
const NOTHING = { vault: null, collection: null }

/** Coffre dont la phrase ouvre l'accès ; `isOpen` se change comme Rust le ferait. */
async function withLockedVault() {
  const vault = { isOpen: false }
  const opened = await openWith([request('a')], { secretReveal: () => (vault.isOpen ? 'valeur' : Promise.reject(failure('secrets.passphrase_required'))) })
  opened.emit({ type: 'vaultChanged', vault: LOCKED })
  return { ...opened, vault }
}

test('le geste attend la réponse, puis se refait ; au démarrage, rien n’est demandé', async () => {
  const { ws, vault, names } = await withLockedVault()
  await settled()
  expect(ws.gate.asked).toEqual(NOTHING)
  const reading = ws.api.secretReveal(reveal)
  await asked(ws)
  expect(ws.gate.asked).toEqual({ vault: { about: 'vault', isGesture: true }, collection: null })
  vault.isOpen = true
  ws.gate.answer('vault', true)
  expect(await reading).toBe('valeur')
  expect(names().filter((name) => name === 'secretReveal')).toHaveLength(2)
})

test('renoncer rend l’erreur d’origine, une seule fois', async () => {
  const { ws, names } = await withLockedVault()
  const reading = ws.api.secretReveal(reveal)
  await asked(ws)
  ws.gate.answer('vault', false)
  await expect(reading).rejects.toMatchObject({ code: 'secrets.passphrase_required' })
  expect(names().filter((name) => name === 'secretReveal')).toHaveLength(1)
})

test('deux gestes refusés ensemble partagent une seule question', async () => {
  const { ws, vault } = await withLockedVault()
  const both = Promise.all([ws.api.secretReveal(reveal), ws.api.secretReveal(reveal)])
  await asked(ws)
  await settled()
  vault.isOpen = true
  ws.gate.answer('vault', true)
  expect(await both).toEqual(['valeur', 'valeur'])
  expect(ws.gate.asked).toEqual(NOTHING)
})

test('une lecture de fond échoue sans rien demander', async () => {
  const { ws, emit } = await openWith([request('a')], { requestPreview: () => Promise.reject(failure('secrets.passphrase_required')) })
  emit({ type: 'vaultChanged', vault: LOCKED })
  await vi.waitFor(() => expect(ws.contexts.of('a').failure?.code).toBe('secrets.passphrase_required'))
  expect(ws.gate.asked).toEqual(NOTHING)
})

test('un refus du coffre alors qu’il est ouvert ne demande pas de phrase', async () => {
  const { ws, emit } = await openWith([request('a')], { variableSave: () => Promise.reject(failure('secrets.no_key')) })
  emit({ type: 'vaultChanged', vault: { type: 'ready' } })
  await expect(ws.api.variableSave({ doc: 'a', target: null, name: 'x', value: 'y', secret: true, field: null })).rejects.toMatchObject({ code: 'secrets.no_key' })
  expect(ws.gate.asked).toEqual(NOTHING)
})

test('l’état du coffre peut suivre le refus de peu', async () => {
  const { ws, emit } = await openWith([request('a')], { variableSave: () => Promise.reject(failure('secrets.no_key')) })
  const saving = ws.api.variableSave({ doc: 'a', target: null, name: 'x', value: 'y', secret: true, field: null })
  setTimeout(() => emit({ type: 'vaultChanged', vault: { type: 'unavailable', failure: failure('secrets.no_key'), canCreate: true } }), 30)
  await asked(ws)
  ws.gate.answer('vault', false)
  await expect(saving).rejects.toMatchObject({ code: 'secrets.no_key' })
})

test('une copie pas encore identifiée pose sa question, sur la bonne collection', async () => {
  const { ws } = await openWith([request('a')], { secretCopy: () => Promise.reject(failure('secrets.copy')) })
  const copying = ws.api.secretCopy(reveal)
  await asked(ws, 'collection')
  expect(ws.gate.asked).toEqual({ vault: null, collection: { about: 'collection', id: collection.id, isGesture: true } })
  ws.gate.answer('collection', false)
  await expect(copying).rejects.toMatchObject({ code: 'secrets.copy' })
})

test('pendant la fermeture, aucune question ne retient la fenêtre', async () => {
  const quitting = pending<void>()
  const { ws, emit } = await openWith([request('a')], { secretReveal: () => Promise.reject(failure('secrets.passphrase_required')), appQuit: () => quitting.promise })
  emit({ type: 'vaultChanged', vault: LOCKED })
  emit({ type: 'closing' })
  await expect(ws.api.secretReveal(reveal)).rejects.toMatchObject({ code: 'secrets.passphrase_required' })
  expect(ws.gate.asked).toEqual(NOTHING)
})

test('une réponse que le coffre refuse le demande par-dessus sa propre question, puis aboutit', async () => {
  const vault = { isOpen: false }
  const { ws, emit } = await openWith([request('a')], { collectionReclaim: () => (vault.isOpen ? collection : Promise.reject(failure('secrets.passphrase_required'))) })
  emit({ type: 'vaultChanged', vault: LOCKED })
  void ws.gate.ask({ about: 'collection', id: collection.id, isGesture: false })
  const reclaiming = ws.api.collectionReclaim({ collection: collection.id, take: true })
  await asked(ws)
  expect(ws.gate.asked.collection).not.toBeNull()
  vault.isOpen = true
  ws.gate.answer('vault', true)
  expect(await reclaiming).toBe(collection)
  expect(ws.gate.asked.collection).not.toBeNull()
})

test('importer dans une collection pas encore identifiée pose sa question, puis l’import reprend', async () => {
  const world = { isKnown: false }
  const plan = { id: '1', kind: 'postmanCollection', name: 'Achats', requests: 0, secrets: [], lines: [] } as ImportPlan
  const { ws, names } = await openWith([request('a')], { importPick: () => plan, importApply: () => (world.isKnown ? { collection: 'c', lines: [] } : Promise.reject(failure('secrets.copy'))) })
  await startImport(ws, { collection: 'c', parent: '' })
  const applying = ws.sheet?.kind === 'import' ? ws.sheet.importing.apply() : null
  await asked(ws, 'collection')
  expect(ws.gate.asked.collection).toMatchObject({ id: 'c' })
  world.isKnown = true
  ws.gate.answer('collection', true)
  await applying
  expect(names().filter((name) => name === 'importApply')).toHaveLength(2)
})

test('un déverrouillage ne rétablit pas un accord de script retiré entre-temps', async () => {
  const { ws, names, emit } = await openWith([request('a')], { requestSend: () => Promise.reject(failure('secrets.passphrase_required')) })
  emit({ type: 'vaultChanged', vault: LOCKED })
  ws.allowScripts(collection.id, true)
  const sending = ws.api.requestSend({ doc: 'a', revision: 1, environment: null, send: 's', confirmed: [], insecure: false, allowMissing: false, scripts: ws.scriptScope(ws.documents.get('a')), answers: [] })
  await asked(ws)
  emit({ type: 'collectionChanged', collection: { ...collection, scriptScope: 'c/other' } })
  expect(ws.scripted.has(collection.id)).toBe(false)
  expect(ws.scriptModules.has(collection.id)).toBe(false)
  ws.gate.answer('vault', true)
  await expect(sending).rejects.toMatchObject({ code: 'ui.doc_stale' })
  expect(names().filter(name => name === 'requestSend')).toHaveLength(1)
})

test('un nouvel accord crée une autre session de variables', async () => {
  const { ws } = await openWith([request('a')])
  const scope = () => ws.scriptScope(ws.documents.get('a'))
  ws.allowScripts(collection.id)
  const first = scope()
  expect(first).not.toBeNull()
  ws.revokeScripts(collection.id)
  expect(scope()).toBeNull()
  ws.allowScripts(collection.id)
  const second = scope()
  expect(second).not.toBe(first)
  ws.allowScripts(collection.id, true)
  expect(scope()).toContain(':modules:')
  ws.allowScripts(collection.id, false)
  expect(scope()).not.toBe(second)
})
