import { expect, test } from 'vitest'
import { History } from './history'

function table() {
  const history = new History<string>((state) => state)
  let now = 'a'
  const write = (next: string, gesture = '') => {
    history.record(now, next, gesture)
    now = next
  }
  const travel = (next: string | null) => (now = next ?? now)
  return { write, undo: () => travel(history.undo(now)), redo: () => travel(history.redo(now)), outside: (next: string) => (now = next) }
}

test('les frappes d’une même case s’annulent ensemble, un retrait à part', () => {
  const { write, undo, redo } = table()
  write('ab', 'case 1')
  write('abc', 'case 1')
  write('retiré')
  expect([undo(), undo(), undo()]).toEqual(['abc', 'a', 'a'])
  expect([redo(), redo(), redo()]).toEqual(['abc', 'retiré', 'retiré'])
  undo()
  write('autre')
  expect(redo()).toBe('autre')
  expect(undo()).toBe('abc')
})

test('un changement venu d’ailleurs n’est jamais effacé par une annulation', () => {
  const { write, undo, outside } = table()
  write('b')
  outside('dehors')
  expect(undo()).toBe('dehors')
  write('c')
  expect(undo()).toBe('dehors')
})

test('vidé, il ne rend plus rien : une valeur rangée au coffre n’a plus à revenir', () => {
  const history = new History<string>((state) => state)
  history.record('a', 'b')
  history.record('b', 'c')
  history.undo('c')
  history.clear()
  expect([history.undo('b'), history.redo('b')]).toEqual([null, null])
})
