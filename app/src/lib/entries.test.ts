import { expect, test } from 'vitest'
import { describe as withDescription, descriptionOf, foundAgain, moved, parsePasted, rekeyed, spotOf } from './entries'
import type { Entry } from './api'

test('coller plusieurs lignes, quel que soit le séparateur', () => {
  expect(parsePasted('Accept: application/json\r\nX-Heure: 12:30\n\n# X-Debug: 1')).toEqual([
    { name: 'Accept', value: 'application/json' },
    { name: 'X-Heure', value: '12:30' },
    { name: 'X-Debug', value: '1', disabled: true },
  ])
  expect(parsePasted('page=1\ntri=a=b')).toEqual([{ name: 'page', value: '1' }, { name: 'tri', value: 'a=b' }])
  expect(parsePasted('nom\tvaleur: 1\nautre\t2')).toEqual([{ name: 'nom', value: 'valeur: 1' }, { name: 'autre', value: '2' }])
  expect(parsePasted('seul\nmot')).toEqual([{ name: 'seul', value: '' }, { name: 'mot', value: '' }])
})

test('une seule ligne se colle dans le champ', () => {
  expect(parsePasted('Accept: */*\n')).toBeNull()
})

test('déplacer une ligne, sans sortir du tableau', () => {
  expect(moved(['a', 'b', 'c'], 0, 2)).toEqual(['b', 'c', 'a'])
  expect(moved(['a', 'b', 'c'], 2, 0)).toEqual(['c', 'a', 'b'])
  expect(moved(['a', 'b'], 1, 2)).toEqual(['a', 'b'])
})

test('une description garde la forme écrite par Bruno', () => {
  const rich = { name: 'a', description: { content: 'x', type: 'text/markdown' } }
  expect(descriptionOf(rich)).toBe('x')
  expect(withDescription(rich, 'y')).toEqual({ name: 'a', description: { content: 'y', type: 'text/markdown' } })
  expect(withDescription({ name: 'a', description: 'x' }, '')).toEqual({ name: 'a' })
})

test('le repère d’une ligne tient au nom et au rang parmi ses homonymes, pas à sa place', () => {
  const [a, first, second] = [{ name: 'Accept' }, { name: 'Cookie' }, { name: ' cookie' }]
  expect([spotOf([a, first, second], 1), spotOf([a, first, second], 2)]).toEqual(['cookie 0', 'cookie 1'])
  expect(spotOf([first, a, second], 2)).toBe('cookie 1')
})

test('une ligne se retrouve après une attente, à sa place d’abord ; changée ou retirée, elle n’est plus là', () => {
  const photo = { name: 'photo', value: 'a.png' }
  const rows = [{ name: 'neuf', value: '1' }, { ...photo }, { ...photo }]
  expect(foundAgain(rows, photo, 2)).toBe(2)
  expect(foundAgain(rows, photo, 0)).toBe(1)
  expect(foundAgain([{ name: 'photo', value: 'b.png' }, { name: 'cle', value: '' }], photo, 1)).toBe(-1)
})

test('un tableau changé ailleurs garde à chaque ligne sa clé ; une neuve n’hérite de personne', () => {
  const rows = (...names: Array<string>) => names.map((name) => ({ name, value: 'x' }))
  let next = 100
  const keys = (before: Array<Entry>, after: Array<Entry>) => rekeyed(before, before.map((_, i) => i), after, () => next++)
  expect(keys(rows('A', 'B'), rows('Cookie', 'A', 'B'))).toEqual([100, 0, 1])
  expect(keys(rows('A', 'B', 'C'), rows('C', 'A'))).toEqual([2, 0])
  // Deux lignes pareilles : chacune la sienne, à son rang.
  expect(keys(rows('A', 'A'), rows('A', 'A'))).toEqual([0, 1])
  // Changée sur place, c'est la même : une adresse retapée renomme son paramètre lettre par lettre.
  expect(keys([{ name: 'pa', value: '1' }, { name: 'b' }], [{ name: 'pag', value: '1' }, { name: 'b' }])).toEqual([0, 1])
  expect(keys([{ name: 'A', value: '1' }], [{ name: 'B' }, { name: 'a', value: '2' }])).toEqual([101, 0])
})
