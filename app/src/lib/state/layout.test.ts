import { afterEach, beforeEach, expect, test, vi } from 'vitest'
import type { Session } from '../api'
import { rowKey } from '../tree'
import { Layout } from './layout.svelte'
import { Tabs } from './tabs.svelte'

const session: Session = {
  tabs: [{ doc: 'd', collection: 'c', path: 'A.yml', name: 'A', method: 'GET', temporary: false }],
  active: 'd',
  expanded: { c: ['', 'Clients'], ferme: [''] },
  treeWidth: 300,
  responsePosition: 'bottom',
  requestShare: [40, 60],
  responseFormat: 'raw',
}

beforeEach(() => void vi.useFakeTimers())
afterEach(() => void vi.useRealTimers())

test('la session se retrouve, sans les collections fermées', () => {
  const layout = new Layout(async () => {})
  const tabs = new Tabs()
  layout.restore(session)
  tabs.restore(session)
  expect(layout.share).toBe(60)
  layout.share = 55
  layout.expanded.delete(rowKey('c', ''))
  expect(layout.toSession(tabs, ['c'])).toEqual({ ...session, expanded: { c: ['Clients'] }, requestShare: [40, 55] })
})

test('sans réglage, la largeur de l’arbre suit la fenêtre, comme la maquette', () => {
  const layout = new Layout(async () => {})
  expect([layout.treeWidthIn(1440), layout.treeWidthIn(1100)]).toEqual([268, 226])
  layout.treeWidth = 300
  expect([layout.treeWidthIn(1440), layout.treeWidthIn(1100)]).toEqual([300, 300])
})

test('elle part une seule fois, 500 ms après le dernier geste', async () => {
  const save = vi.fn(async () => {})
  const layout = new Layout(save)
  layout.changed()
  await vi.advanceTimersByTimeAsync(400)
  layout.changed()
  await vi.advanceTimersByTimeAsync(499)
  expect(save).not.toHaveBeenCalled()
  await vi.advanceTimersByTimeAsync(1)
  expect(save).toHaveBeenCalledOnce()
})
