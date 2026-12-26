import { afterEach, beforeEach, expect, test, vi } from 'vitest'
import type { Api, Doc, Draft, RequestFile } from '../api'
import { Documents } from './documents.svelte'

const received = (more: Partial<Doc> = {}): Doc => ({
  id: 'd1',
  collection: 'c',
  path: 'a.yml',
  kind: 'request',
  name: 'A',
  content: { type: 'value', value: { http: { url: '/a' }, inconnu: 1 } },
  revision: 1,
  base: 'v1',
  state: 'saved',
  issues: [],
  ...more,
})

function setup(answer: (revision: number) => Promise<Draft> = async () => ({ state: 'draft', issues: [] })) {
  const docDraft = vi.fn((args: { revision: number }) => answer(args.revision))
  const docClose = vi.fn(async () => {})
  const docRevert = vi.fn(async () => received())
  const failures = vi.fn()
  const documents = new Documents({ docDraft, docClose, docRevert } as unknown as Api, () => {}, failures)
  const doc = documents.receive(received())
  const type = (url: string) => documents.editValue<RequestFile>(doc, (file) => ({ ...file, http: { ...file.http, url } }))
  return { documents, doc, type, docDraft, docClose, failures }
}

beforeEach(() => void vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout', 'Date'] }))
afterEach(() => void vi.useRealTimers())

test('le brouillon part 300 ms après la dernière frappe, avec sa révision et sa version de fichier', async () => {
  const { doc, type, docDraft } = setup()
  type('/ab')
  expect(doc.isModified).toBe(true)
  await vi.advanceTimersByTimeAsync(200)
  type('/abc')
  await vi.advanceTimersByTimeAsync(299)
  expect(docDraft).not.toHaveBeenCalled()
  await vi.advanceTimersByTimeAsync(1)
  expect(docDraft).toHaveBeenCalledExactlyOnceWith({
    doc: 'd1',
    revision: 3,
    base: 'v1',
    content: { type: 'value', value: { http: { url: '/abc' }, inconnu: 1 } },
  })
})

test('en frappe continue, il part au moins une fois par seconde', async () => {
  const { type, docDraft } = setup()
  for (let i = 0; i < 21; i++) {
    type(`/${i}`)
    await vi.advanceTimersByTimeAsync(100)
  }
  expect(docDraft).toHaveBeenCalledTimes(2)
})

test('vider envoie tout de suite, une seule fois', async () => {
  const { documents, type, docDraft } = setup()
  type('/b')
  await Promise.all([documents.flush('d1'), documents.flush('d1')])
  await vi.advanceTimersByTimeAsync(2000)
  expect(docDraft).toHaveBeenCalledTimes(1)
})

test('vider pendant un envoi en cours attend aussi la frappe suivante', async () => {
  const done: Array<() => void> = []
  const { documents, type, docDraft } = setup(() => new Promise((ok) => done.push(() => ok({ state: 'draft', issues: [] }))))
  type('/b')
  const first = documents.flush('d1')
  type('/c')
  const second = documents.flush('d1')
  done[0]!()
  await first
  await vi.waitFor(() => expect(docDraft).toHaveBeenCalledTimes(2))
  done[1]!()
  await second
  expect(docDraft.mock.calls.map(([args]) => args.revision)).toEqual([2, 3])
})

test('revenir au texte du fichier rend l’onglet « enregistré » : Rust seul en juge', async () => {
  const { documents, doc, type } = setup(async () => ({ state: 'saved', issues: [] }))
  type('/a')
  await documents.flush('d1')
  expect(doc.isModified).toBe(false)
})

test('une réponse en retard ne remplace pas ce que l’utilisateur tape', () => {
  const { documents, doc, type } = setup()
  type('/tapé')
  documents.receive(received({ revision: 1, base: 'v2', name: 'Renommée', path: 'b.yml', state: 'conflict' }))
  expect((doc.value as RequestFile).http?.url).toBe('/tapé')
  expect([doc.name, doc.path, doc.state, doc.base]).toEqual(['Renommée', 'b.yml', 'conflict', 'v1'])
})

test('sans frappe en attente, le fichier relu remplace l’écran', () => {
  const { documents, doc } = setup()
  documents.receive(received({ base: 'v2', content: { type: 'value', value: { http: { url: '/dehors' } } } }))
  expect((doc.value as RequestFile).http?.url).toBe('/dehors')
  expect(doc.base).toBe('v2')
})

test('un brouillon abandonné ne renaît pas', async () => {
  const { documents, doc, type, docDraft } = setup()
  type('/perdu')
  await documents.revert(doc)
  expect((doc.value as RequestFile).http?.url).toBe('/a')
  expect(doc.isModified).toBe(false)
  type('/perdu aussi')
  await documents.close('d1')
  await vi.advanceTimersByTimeAsync(2000)
  expect(docDraft).not.toHaveBeenCalled()
  expect(documents.all).toEqual([])
})

test('un brouillon refusé est signalé, puis repart avec l’action suivante', async () => {
  let isDown = true
  const { documents, type, docDraft, failures } = setup(async () => {
    if (isDown) throw { code: 'ui.storage', params: {}, field: null }
    return { state: 'draft', issues: [] }
  })
  type('/b')
  await expect(documents.flush('d1')).rejects.toMatchObject({ code: 'ui.storage' })
  expect(failures).toHaveBeenCalledOnce()
  isDown = false
  await documents.flushAll()
  expect(docDraft).toHaveBeenCalledTimes(2)
})

test('la fin d’un enregistrement ne déclare pas « enregistré » ce qui a été tapé depuis', async () => {
  const { documents, doc, type } = setup()
  type('/a')
  await documents.flush('d1')
  type('/aPERDU')
  documents.receive(received({ revision: 2, state: 'saved' }))
  expect(doc.isModified).toBe(true)
  expect((doc.value as RequestFile).http?.url).toBe('/aPERDU')
})

test('après « prendre celle du disque », les commandes citent la révision que Rust connaît', async () => {
  const { documents, doc, type, docDraft } = setup()
  type('/abc')
  await documents.revert(doc)
  expect(doc.confided).toBe(1)
  await documents.flush('d1')
  expect(docDraft).not.toHaveBeenCalled()
  type('/suite')
  await documents.flush('d1')
  expect(docDraft).toHaveBeenCalledExactlyOnceWith(expect.objectContaining({ revision: 3 }))
})

test('un document qui se ferme ne confie plus rien : l’envoi d’un autre, au même moment, n’échoue pas à cause de lui', async () => {
  const { documents, type, docDraft, docClose } = setup()
  const closed = Promise.withResolvers<void>()
  docClose.mockImplementation(() => closed.promise)
  type('/abandonnée')
  const closing = documents.close('d1')
  await vi.advanceTimersByTimeAsync(0)
  await documents.flushAll()
  expect(docDraft).not.toHaveBeenCalled()
  closed.resolve()
  await closing
  expect(documents.get('d1')).toBeNull()
})
