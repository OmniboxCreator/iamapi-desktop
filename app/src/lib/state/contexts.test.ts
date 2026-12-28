import { afterEach, beforeEach, expect, test, vi } from 'vitest'
import type { Api, Doc, Preview, RequestFile } from '../api'
import { Contexts } from './contexts.svelte'
import { Documents } from './documents.svelte'

beforeEach(() => void vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout', 'Date'] }))
afterEach(() => void vi.useRealTimers())

function setup() {
  const answers: Array<(preview: Preview) => void> = []
  const requestPreview = vi.fn((_: { revision: number; environment: string | null }) => new Promise<Preview>((ok) => answers.push(ok)))
  const api = { requestPreview, docDraft: async () => ({ state: 'draft', issues: [] }), variablesList: async () => [] } as unknown as Api
  const documents = new Documents(api, (doc, isReceived) => contexts.schedule(doc, isReceived), () => {})
  const place = { environment: 'recette' as string | null }
  const contexts: Contexts = new Contexts(api, documents, () => place.environment)
  const onDisk = { id: 'd', kind: 'request', content: { type: 'value', value: {} }, revision: 1, state: 'saved', issues: [] } as unknown as Doc
  const doc = documents.receive(onDisk)
  const pull = () => documents.receive({ ...onDisk, content: { type: 'value', value: { http: { url: '/neuf' } } } })
  const type = (url: string) => documents.editValue<RequestFile>(doc, (file) => ({ ...file, http: { url } }))
  return { answers, requestPreview, contexts, doc, type, pull, place }
}
const preview = (address: string) => ({ address }) as Preview

test('l’aperçu part 150 ms après la frappe, une fois le brouillon confié', async () => {
  const { answers, requestPreview, contexts, type } = setup()
  type('/a')
  await vi.advanceTimersByTimeAsync(149)
  expect(requestPreview).not.toHaveBeenCalled()
  await vi.advanceTimersByTimeAsync(1)
  expect(requestPreview).toHaveBeenCalledExactlyOnceWith({ doc: 'd', revision: 2, environment: 'recette', answers: [] })
  answers[0]!(preview('http://a'))
  await vi.advanceTimersByTimeAsync(0)
  expect(contexts.of('d').preview?.address).toBe('http://a')
})

test('un aperçu plus vieux que l’écran est jeté, puis redemandé', async () => {
  const { answers, requestPreview, contexts, type } = setup()
  type('/a')
  await vi.advanceTimersByTimeAsync(150)
  type('/ab')
  answers[0]!(preview('http://a'))
  await vi.advanceTimersByTimeAsync(150)
  expect(contexts.of('d').preview).toBeNull()
  expect(requestPreview).toHaveBeenCalledTimes(2)
  answers[1]!(preview('http://ab'))
  await vi.advanceTimersByTimeAsync(0)
  expect(contexts.of('d').preview?.address).toBe('http://ab')
})

test('un fichier relu pendant le calcul, à révision égale : l’aperçu de l’ancien est jeté, puis redemandé', async () => {
  const { answers, contexts, doc, pull } = setup()
  const running = contexts.refresh(doc)
  await vi.advanceTimersByTimeAsync(0)
  pull()
  answers[0]!(preview('http://ancien'))
  await running
  expect(contexts.of('d').preview).toBeNull()
  await vi.advanceTimersByTimeAsync(150)
  answers[1]!(preview('http://neuf'))
  await vi.advanceTimersByTimeAsync(0)
  expect(contexts.of('d').preview?.address).toBe('http://neuf')
})

test('une frappe à n’importe quel moment du calcul : l’aperçu d’avant ne passe jamais pour le sien', async () => {
  for (let turns = 0; turns < 12; turns++) {
    const { answers, requestPreview, contexts, doc, type } = setup()
    void contexts.refresh(doc)
    for (let i = 0; i < turns; i++) await Promise.resolve()
    type('/a')
    for (let i = 0; i < 3; i++) {
      await vi.advanceTimersByTimeAsync(150)
      for (const [n, answer] of answers.entries()) answer(preview(`révision ${requestPreview.mock.calls[n]![0].revision}`))
    }
    await vi.advanceTimersByTimeAsync(0)
    expect(contexts.of('d').preview?.address, `${turns} tours`).toBe('révision 2')
  }
})

test('un aperçu calculé pour un autre environnement ne s’affiche pas', async () => {
  const { answers, contexts, doc, place } = setup()
  const running = contexts.refresh(doc)
  await vi.advanceTimersByTimeAsync(0)
  place.environment = 'production'
  answers[0]!(preview('https://recette'))
  await running
  expect(contexts.of('d').preview).toBeNull()
})

test('les variables se lisent une fois la frappe confiée, et une réponse dépassée est jetée', async () => {
  const order: Array<string> = []
  const lists: Array<(variables: Array<unknown>) => void> = []
  const api = {
    docDraft: async () => (order.push('docDraft'), { state: 'draft', issues: [] }),
    variablesList: () => (order.push('variablesList'), new Promise((ok) => lists.push(ok))),
    requestPreview: async () => preview('http://a'),
  } as unknown as Api
  const documents = new Documents(api, () => {}, () => {})
  const place = { environment: 'recette' }
  const contexts = new Contexts(api, documents, () => place.environment)
  const doc = documents.receive({ id: 'd', kind: 'request', content: { type: 'value', value: {} }, revision: 1, state: 'saved', issues: [] } as unknown as Doc)
  documents.editValue(doc, (file) => ({ ...file, a: 1 }))
  contexts.schedule(doc, true)
  await vi.advanceTimersByTimeAsync(150)
  expect(order).toEqual(['docDraft', 'variablesList'])
  place.environment = 'production'
  const again = contexts.refresh(doc)
  lists[0]!([{ name: 'host', value: 'recette' }])
  await vi.advanceTimersByTimeAsync(0)
  expect(contexts.of('d').variables).toBeNull()
  lists[1]!([{ name: 'host', value: 'production' }])
  await again
  expect(contexts.of('d').variables?.get('host')?.value).toBe('production')
})
