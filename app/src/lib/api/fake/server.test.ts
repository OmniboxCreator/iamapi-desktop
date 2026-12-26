import { expect, test } from 'vitest'
import { answer, View } from './server'

const body = '{"a":{"b":[1,2],"c":3},"d":"b"}'
const texts = (view: View) => view.rows(0, 100).map((row) => row.text.trim())

test('replier cache les lignes entre les accolades, déplier les rend', () => {
  const view = new View('v', body, 'json', 'pretty', 120)
  const before = texts(view)
  expect(view.fold(1)).toBe(before.length - 5)
  expect(texts(view)).toEqual(['{', '"a": {', '},', '"d": "b"', '}'])
  expect(view.rows(1, 1)[0]?.fold).toEqual({ type: 'closed', lines: 5 })
  expect(view.fold(1)).toBe(before.length)
  expect(texts(view)).toEqual(before)
})

test('la recherche rouvre un passage replié et tourne en boucle', () => {
  const view = new View('v', body, 'json', 'pretty', 120)
  view.fold(1)
  const match = view.search('B', 0)
  expect(match).toMatchObject({ index: 0, total: 2, row: 2, start: 5 })
  expect(view.search('b', -1)?.index).toBe(1)
  expect(view.search('absent', 0)).toBeNull()
})

test('une ligne énorme se lit par rangées de 120 caractères', () => {
  const view = new View('v', 'x'.repeat(150_000) + 'fin', 'text', 'raw', 120)
  expect(view.info.whole).toBe(false)
  expect(view.info.rows).toBe(1251)
  expect(view.rows(1, 1)[0]).toMatchObject({ line: 0 })
  expect(view.search('fin', 0)).toMatchObject({ row: 1250, start: 0 })
})

test('copier un passage rejoint les rangées d’une même ligne et prend les lignes repliées', () => {
  const raw = new View('v', `${'x'.repeat(150_000)}\nfin`, 'text', 'raw', 100)
  expect(raw.slice({ row: 0, start: 50 }, { row: 2, start: 10 })).toBe('x'.repeat(160))
  expect(raw.slice({ row: 1499, start: 99 }, { row: 1500, start: 2 })).toBe('x\nfi')
  const pretty = new View('v', body, 'json', 'pretty', 120)
  const whole = pretty.text
  pretty.fold(1)
  expect(pretty.slice({ row: 0, start: 0 }, { row: 4, start: 1 })).toBe(whole)
})

test('la réponse a la taille demandée', () => {
  for (const megabytes of [0.2, 1, 10]) expect(new TextEncoder().encode(answer('GET', `http://h/mesures?mo=${megabytes}`, '').body).length / 1024 ** 2 / megabytes).toBeCloseTo(1, 1)
})
