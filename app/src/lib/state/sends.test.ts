import { expect, test } from 'vitest'
import type { Exchange } from '../api'
import { RECENT_LIMIT, Sends } from './sends.svelte'

const exchange = (response: string) => ({ response, status: 200 }) as Exchange
const a: Parameters<Sends['run']>[0] = { id: 'a', name: 'A', collection: 'c', path: 'a.yml' }
const b = { id: 'b', name: 'B', collection: null, path: null }

test('deux documents envoient en même temps, chacun garde sa réponse et ses étapes', async () => {
  const sends = new Sends()
  const answers: Record<string, (exchange: Exchange) => void> = {}
  const ids: Record<string, string> = {}
  const start = (doc: typeof a) =>
    sends.run(doc, null, (send) => {
      ids[doc.id] = send
      return new Promise((ok) => (answers[doc.id] = ok))
    })
  const [first, second] = [start(a), start(b)]
  sends.progress(ids.b!, 'dns', 3)
  expect(sends.of('a').current?.steps).toEqual([])
  expect(sends.of('b').current?.steps).toEqual([{ phase: 'dns', at: 3 }])
  answers.b!(exchange('rb'))
  expect(await second).toBe('done')
  expect(sends.of('a').current).not.toBeNull()
  answers.a!(exchange('ra'))
  await first
  expect([sends.of('a').shown?.response, sends.of('b').shown?.response]).toEqual(['ra', 'rb'])
  expect(sends.recent.map((recent) => recent.exchange.response)).toEqual(['ra', 'rb'])
})

test('un document n’a qu’un envoi à la fois', async () => {
  const sends = new Sends()
  let answer: (exchange: Exchange) => void = () => {}
  const first = sends.run(a, null, () => new Promise((ok) => (answer = ok)))
  expect(await sends.run(a, null, async () => exchange('double'))).toBe('busy')
  answer(exchange('r1'))
  await first
  expect(sends.recent).toHaveLength(1)
})

test('annuler garde la réponse affichée ; un échec la remplace', async () => {
  const sends = new Sends()
  await sends.run(a, null, async () => exchange('r1'))
  const reject = (code: string) => sends.run(a, null, () => Promise.reject({ code, params: {}, field: null }))
  expect(await reject('ui.cancelled')).toBe('cancelled')
  expect(sends.of('a').shown?.response).toBe('r1')
  expect(sends.of('a').isCancelled).toBe(true)
  expect(await reject('net.dns')).toBe('failed')
  expect(sends.of('a').shown).toBeNull()
  expect(sends.of('a').broken?.failure.code).toBe('net.dns')
})

test('un envoi annulé dit s’il avait été confié à Rust', async () => {
  const sends = new Sends()
  for (const isHanded of [false, true, false]) {
    await sends.run(a, null, async (_, hand) => {
      if (isHanded) hand('https://a.example')
      throw { code: 'ui.cancelled', params: {}, field: null }
    })
    expect(sends.of('a').mayHaveLeft).toBe(isHanded)
  }
})

test('rouvrir un envoi passé, puis revenir à la dernière réponse', async () => {
  const sends = new Sends()
  await sends.run(a, null, async () => exchange('r1'))
  await sends.run(a, null, async () => exchange('r2'))
  sends.view('a', sends.recent[1]!.exchange)
  expect(sends.of('a').shown?.response).toBe('r1')
  sends.back('a')
  expect(sends.of('a').shown?.response).toBe('r2')
})

test('la liste est bornée, et la vider ne rend que les réponses devenues inutiles', async () => {
  const sends = new Sends()
  for (let i = 0; i < RECENT_LIMIT + 5; i++) await sends.run(a, null, async () => exchange(`r${i}`))
  expect(sends.recent).toHaveLength(RECENT_LIMIT)
  const dropped = sends.clearRecent()
  expect(dropped).toHaveLength(RECENT_LIMIT - 1)
  expect(dropped).not.toContain(`r${RECENT_LIMIT + 4}`)
  expect(sends.of('a').shown).not.toBeNull()
})

test('fermer un onglet garde ses envois, sauf si la requête n’a pas de fichier', async () => {
  const sends = new Sends()
  await sends.run(a, null, async () => exchange('ra'))
  await sends.run(b, null, async () => exchange('rb'))
  sends.forget('a')
  sends.forget('b')
  expect(sends.recent.map((recent) => recent.exchange.response)).toEqual(['ra'])
})

test('une requête renommée ou déplacée garde ses envois', async () => {
  const sends = new Sends()
  await sends.run({ ...a, path: 'Clients/Liste/a.yml' }, null, async () => exchange('ra'))
  sends.relocate('c', 'Clients', 'Personnes')
  expect(sends.recent[0]?.path).toBe('Personnes/Liste/a.yml')
  sends.relocate('autre', 'Personnes', 'x')
  sends.relocate('c', 'Pers', 'x')
  expect(sends.recent[0]?.path).toBe('Personnes/Liste/a.yml')
})

test('effacer la réponse affichée l’ôte aussi des derniers envois, et la rend à Rust', async () => {
  const sends = new Sends()
  await sends.run(a, null, async () => exchange('r1'))
  await sends.run(a, null, async () => exchange('r2'))
  // D'abord l'envoi passé que l'on regarde : la dernière réponse revient.
  sends.view('a', sends.recent[1]!.exchange)
  expect(sends.clear('a')).toBe('r1')
  expect(sends.of('a').shown?.response).toBe('r2')
  expect(sends.recent.map((recent) => recent.exchange.response)).toEqual(['r2'])
  expect(sends.clear('a')).toBe('r2')
  expect(sends.of('a').shown).toBeNull()
  expect(sends.recent).toEqual([])
  expect(sends.clear('a')).toBeNull()
})

test('effacer un échec qui n’a jamais eu de réponse l’efface aussi', async () => {
  const sends = new Sends()
  await sends.run(a, null, () => Promise.reject({ code: 'net.refused', params: {}, field: null }))
  expect(sends.clear('a')).toBeNull()
  expect(sends.of('a').broken).toBeNull()
})

test('effacer un échec ne fait pas revenir une réponse plus ancienne', async () => {
  const sends = new Sends()
  await sends.run(a, null, async () => exchange('r1'))
  await sends.run(a, null, () => Promise.reject({ code: 'net.refused', params: {}, field: null }))
  expect(sends.clear('a')).toBe('r1')
  expect(sends.of('a').shown).toBeNull()
  expect(sends.of('a').broken).toBeNull()
})
