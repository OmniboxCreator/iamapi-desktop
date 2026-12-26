import { expect, test } from 'vitest'
import type { Session, Tab } from '../api'
import { Tabs } from './tabs.svelte'

const tab = (doc: string, temporary = false): Tab => ({ doc, collection: 'c', path: `D/${doc}`, name: doc, method: 'GET', temporary })
const opened = (...docs: Array<string>) => {
  const tabs = new Tabs()
  for (const doc of docs) tabs.open(tab(doc))
  return tabs
}
const order = (tabs: Tabs) => tabs.list.map((t) => t.doc).join('')

test('un onglet s’ouvre après l’actif, et une seule fois', () => {
  const tabs = opened('a', 'b', 'c')
  tabs.active = 'a'
  tabs.open(tab('d'))
  expect(order(tabs)).toBe('adbc')
  tabs.open(tab('b'))
  expect([order(tabs), tabs.active]).toEqual(['adbc', 'b'])
})

test('un onglet temporaire est remplacé, sauf s’il a été gardé', () => {
  const tabs = opened('a')
  expect(tabs.open(tab('t1', true))).toBeNull()
  expect(tabs.open(tab('t2', true))).toBe('t1')
  expect(order(tabs)).toBe('at2')
  tabs.keep('t2')
  expect(tabs.open(tab('t3', true))).toBeNull()
  expect(order(tabs)).toBe('at2t3')
})

test('fermer donne la main au voisin de droite, sinon de gauche', () => {
  const tabs = opened('a', 'b', 'c')
  tabs.active = 'b'
  tabs.close('b')
  expect(tabs.active).toBe('c')
  tabs.close('c')
  expect(tabs.active).toBe('a')
  tabs.close('a')
  expect(tabs.active).toBeNull()
})

test('les onglets d’une collection ou d’un dossier se retrouvent sans avoir été lus', () => {
  const tabs = opened('a', 'b')
  tabs.openBehind({ ...tab('x'), collection: 'autre' })
  const docs = (list: Array<Tab>) => list.map((t) => t.doc)
  expect(tabs.active).toBe('b')
  expect(docs(tabs.inside('c'))).toEqual(['a', 'b'])
  expect(docs(tabs.inside('c', 'D'))).toEqual(['a', 'b'])
  expect(docs(tabs.inside('c', 'D/b'))).toEqual(['b'])
  expect(docs(tabs.inside('c', 'D/'))).toEqual([])
})

test('une session abîmée n’active pas un onglet absent', () => {
  const tabs = new Tabs()
  tabs.restore({ tabs: [tab('a')], active: 'disparu' } as Session)
  expect(tabs.active).toBe('a')
})
