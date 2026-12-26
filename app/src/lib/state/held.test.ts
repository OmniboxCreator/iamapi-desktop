// Valeurs qui attendent le coffre : chacune reste à sa ligne, quoi que l'on fasse des autres.

import { expect, test } from 'vitest'
import type { FileVariable } from '../api'
import { followLines, hold, lineSpots } from './held.svelte'
import { openWith, request } from './testing'

const secret = (name: string): FileVariable => ({ name, secret: true })
const plain = (name: string): FileVariable => ({ name, value: 'x' })

async function table(...first: Array<FileVariable>) {
  const { ws } = await openWith([request('a')])
  let lines = first
  const heldAt = (at: number) => hold(ws, { doc: 'a', spot: lineSpots(lines)[at]!, label: '', save: async () => {} })
  /** `moves` : nouveau rang de chaque ligne. Rust rend ses propres objets : rien d'autre ne dit laquelle est laquelle. */
  function change(next: Array<FileVariable>, moves = lines.map((_, at) => at)) {
    followLines(ws, 'a', lines, next, moves)
    lines = structuredClone(next)
  }
  return {
    change,
    type: (at: number, value: string) => heldAt(at).set(value),
    shown: () => lines.map((line, at) => (line.secret ? heldAt(at).value : undefined)),
    rename: (at: number, ...names: Array<string>) => names.forEach((name) => change(lines.with(at, { ...lines[at]!, name }))),
    waiting: () => ws.unstored.size,
  }
}

test('un nom qui en traverse un autre ne lui prend rien, secret ou non, dessus ou dessous', async () => {
  for (const other of [plain('x'), secret('key')])
    for (const at of [0, 1]) {
      const own = 1 - at
      const { type, shown, rename } = await table(...(at ? [secret('jeton'), other] : [other, secret('jeton')]))
      type(own, 'à jeton')
      rename(at, 'jeton', 'jeton_', 'jeton_admin')
      expect(shown()[own]).toBe('à jeton')
      expect(shown()[at] ?? null).toBeNull()
    }
})

test('deux valeurs qui attendent se croisent sans se mélanger', async () => {
  const { type, shown, rename } = await table(secret('a'), secret('b'))
  type(0, 'à a')
  type(1, 'à b')
  rename(0, 'b')
  expect(shown()).toEqual(['à a', 'à b'])
  rename(1, 'a')
  expect(shown()).toEqual(['à a', 'à b'])
  rename(0, '', 'c')
  expect(shown()).toEqual(['à a', 'à b'])
})

test('retirer ou déplacer une ligne ne donne pas sa valeur à celle du même nom ; annuler la rend', async () => {
  const [a, b] = [secret('a'), secret('b')]
  const { type, shown, change, rename, waiting } = await table(a, a, b)
  type(0, 'à la première')
  change([a, a, b], [1, 0, 2])
  expect(shown()).toEqual([null, 'à la première', null])
  change([a, b], [0, -1, 1])
  expect(shown()).toEqual([null, null])
  expect(waiting()).toBe(1)
  change([a, a, b], [0, 2])
  expect(shown()).toEqual([null, 'à la première', null])
  change([a, b], [-1, 0, 1])
  expect(shown()).toEqual(['à la première', null])
  change([b], [-1, 0])
  expect(shown()).toEqual([null])
  // Le nom d'une ligne retirée se tape aussi.
  rename(0, 'a', 'a_2')
  expect(shown()).toEqual([null])
})
