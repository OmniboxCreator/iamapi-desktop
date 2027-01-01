import { expect, test } from 'vitest'
import type { SeriesEntry, SeriesItem } from './api'
import { inOrder, isKept, isUnchecked, LINE, placed, SeriesLines, wholeOf } from './series'

const item = (path: string, tags: Array<string> = [], tested = false): SeriesItem => ({ path, name: path, method: 'GET', tags, tested, scripted: tested, failure: null })
const entry = (more: Partial<SeriesEntry>): SeriesEntry => ({ rank: 0, iteration: 0, path: 'a', name: 'a', outcome: 'passed', method: 'GET', address: '', status: 200, duration: 1, size: 0, checks: [], journal: [], error: null, kept: true, ...more })
const NONE = { tags: [], without: [], testedOnly: false }

test('une étiquette suffit, une exclue l’emporte, et « avec des tests » s’y ajoute', () => {
  const both = item('a', ['smoke', 'lent'], true)
  expect(isKept(item('a'), NONE)).toBe(true)
  expect(isKept(item('a'), { ...NONE, tags: ['smoke'] })).toBe(false)
  expect(isKept(both, { ...NONE, tags: ['smoke', 'autre'] })).toBe(true)
  expect(isKept(both, { ...NONE, tags: ['smoke'], without: ['lent'] })).toBe(false)
  expect(isKept(item('a', ['smoke']), { ...NONE, tags: ['smoke'], testedOnly: true })).toBe(false)
  expect(isKept(both, { ...NONE, testedOnly: true })).toBe(true)
})

test('l’ordre choisi reste quand l’arbre change : une disparue s’en va, une nouvelle suit sa voisine', () => {
  const paths = (items: Array<SeriesItem>) => items.map(({ path }) => path).join('')
  const tree = ['a', 'b', 'c'].map((path) => item(path))
  expect(inOrder(tree, null)).toBe(tree)
  expect(paths(inOrder(tree, ['c', 'a', 'b']))).toBe('cab')
  expect(paths(inOrder([item('a'), item('n'), item('c')], ['c', 'a', 'b']))).toBe('can')
  expect(paths(inOrder([item('n'), item('m'), item('a')], ['a']))).toBe('nma')
})

test('ranger avant ou après une autre', () => {
  expect(placed(['a', 'b', 'c'], 'a', 'c', 'after')).toEqual(['b', 'c', 'a'])
  expect(placed(['a', 'b', 'c'], 'c', 'a', 'before')).toEqual(['c', 'a', 'b'])
  expect(placed(['a', 'b'], 'a', 'a', 'after')).toEqual(['a', 'b'])
})

test('un nombre hors des bornes, ou autre chose, ne passe pas', () => {
  expect(['1', ' 20 ', '0', '21', '', '2.5', '-1', '1e1'].map((text) => wholeOf('lanes', text))).toEqual([1, 20, null, null, null, null, null, null])
  expect(wholeOf('delay', '0')).toBe(0)
})

test('un 404 ne se signale que si rien ne l’a regardé', () => {
  expect(isUnchecked(entry({ status: 404 }))).toBe(true)
  expect(isUnchecked(entry({ status: 404, checks: [{ name: 't', failure: null }] }))).toBe(false)
  expect(isUnchecked(entry({ status: 404, outcome: 'failed' }))).toBe(false)
  expect(isUnchecked(entry({ status: 399 }))).toBe(false)
})

test('chaque ligne à sa hauteur, retrouvée d’après le défilement', () => {
  const lines = new SeriesLines()
  expect(lines.at(0)).toBe(0)
  for (const outcome of ['passed', 'failed', 'passed'] as const) lines.push(entry({ outcome }))
  expect(lines.list.map(({ top }) => top)).toEqual([0, LINE.plain, LINE.plain + LINE.told])
  expect(lines.height).toBe(2 * LINE.plain + LINE.told)
  expect([0, 27, 28, 73, 74, 9999].map((top) => lines.at(top))).toEqual([0, 0, 1, 1, 2, 2])
})
