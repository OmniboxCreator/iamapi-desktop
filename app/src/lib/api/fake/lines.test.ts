// Mêmes cas que `tests/renamed.rs` : le faux cœur ne doit pas être plus sévère, ni plus permissif, que le vrai.

import { expect, test } from 'vitest'
import type { FileVariable } from '../index'
import { DraftLines, isApart } from './lines'

const rows = (names: Array<string>): Array<FileVariable> => names.map((name) => ({ name, secret: true }))

function typed(...drafts: Array<Array<string>>) {
  const lines = new DraftLines(rows(drafts[0]!))
  for (const draft of drafts.slice(1)) lines.follow(rows(draft))
  return lines
}

test('une ligne renommée retrouve sa valeur sous l’ancien nom, même échangée', () => {
  const swapped = typed(['a', 'b'], ['x', 'b'], ['x', 'a'], ['b', 'a'])
  expect([swapped.sourceOf('a'), swapped.sourceOf('b')]).toEqual(['b', 'a'])
  expect(swapped.moves).toEqual([{ from: 'a', to: 'b' }, { from: 'b', to: 'a' }])
  expect(typed(['a', 'b'], ['b', 'b']).moves).toEqual([])
})

test('une valeur saisie avant d’enregistrer ne prend la place d’aucune autre', () => {
  expect(typed(['a']).place('a')).toBe('a')
  const swapped = typed(['a', 'b'], ['x', 'b'], ['x', 'a'], ['b', 'a'])
  const place = swapped.place('b')
  expect(isApart(place)).toBe(true)
  expect(swapped.place('b')).toBe(place)
  expect(swapped.moves).toEqual([{ from: place, to: 'b' }, { from: 'b', to: 'a' }])
  // Nom repris d'une ligne renommée, et rangé avant que la sienne ne soit déclarée.
  const reused = typed(['a'], ['c'])
  const coming = reused.place('a')
  reused.follow(rows(['c', 'a']))
  expect(reused.moves).toEqual([{ from: 'a', to: 'c' }, { from: coming, to: 'a' }])
})

test('revenu au fichier : la valeur saisie reste à la variable qui a retrouvé son nom, à elle seule', () => {
  const lines = typed(['a', 'b'], ['c', 'b'])
  const place = lines.place('c')
  lines.follow(rows(['a', 'b']))
  expect(lines.undone).toEqual([{ from: place, to: 'a' }])
  // Plusieurs annulations reçues d'un coup : deux lignes semblent avoir changé de place.
  const swapped = typed(['a', 'b'], ['x', 'b'], ['x', 'a'], ['b', 'a'])
  swapped.place('b')
  swapped.follow(rows(['a', 'b']))
  expect(swapped.undone).toEqual([])
})
