import { expect, test, vi } from 'vitest'
import type { Variable } from '../api'
import { Completer } from './completer.svelte'

// Un champ tel que `lib/caret` le lit ; la page elle-même est essayée par les parcours.
const replaceText = vi.hoisted(() => vi.fn())
vi.mock('../caret', () => ({
  caretOf: (element: { value: string; caret: number } | null) => element && { element, text: element.value, caret: element.caret, base: 0 },
  placeOf: () => ({}),
  replaceText,
}))
vi.stubGlobal('HTMLInputElement', class {})

const variable = (name: string): Variable => ({ name, value: '1', written: '1', secret: false, missing: false, origin: { level: 'collection', name: '', path: '' }, shadows: [] })
const VARIABLES = new Map(Array.from({ length: 60 }, (_, i) => variable(`nom_${i}`)).map((one) => [one.name, one]))

function setup(suggest?: string) {
  replaceText.mockClear()
  const attributes = new Map<string, string>()
  const field = { value: '', caret: 0, isConnected: true, dataset: { suggest }, setAttribute: (name: string, value: string) => attributes.set(name, value), removeAttribute: (name: string) => attributes.delete(name) }
  const completer = new Completer(() => VARIABLES, () => {})
  const type = (text: string) => {
    Object.assign(field, { value: text, caret: text.length })
    completer.refresh(field as unknown as Element)
  }
  const press = (key: string, more = {}) => completer.press({ key, code: key === ' ' ? 'Space' : key, target: field, ...more } as unknown as KeyboardEvent)
  return { completer, type, press, attributes, field }
}

test('deux accolades ouvrent la liste, le premier nom choisi ; Entrée l’écrit et ne fait rien d’autre', () => {
  const { completer, type, press, attributes } = setup()
  type('{')
  expect(completer.shown).toBeNull()
  expect(press('Enter')).toBe(false)
  type('{{')
  expect(completer.shown).toMatchObject({ active: 0, hidden: 40 })
  expect(attributes.get('aria-activedescendant')).toBe('completion-0')
  press('ArrowDown')
  expect(press('Enter')).toBe(true)
  expect(replaceText).toHaveBeenCalledWith(expect.anything(), 0, 2, '{{nom_1}}')
  expect(completer.shown).toBeNull()
  expect(attributes.has('aria-activedescendant')).toBe(false)
})

test('Échap la referme pour ce nom ; un autre la rouvre', () => {
  const { completer, type, press } = setup()
  type('{{n')
  expect(press('Escape')).toBe(true)
  type('{{no')
  type('{{nom')
  expect(completer.shown).toBeNull()
  // Refermée, elle ne retient plus rien.
  expect(press('Escape')).toBe(false)
  type('{{nom}}/{{n')
  expect(completer.shown).not.toBeNull()
})

test('en-têtes : rien n’est choisi d’avance, Tab et Entrée gardent leur effet', () => {
  const { completer, type, press } = setup('header-name')
  type('Acc')
  expect(completer.shown).toMatchObject({ active: -1 })
  expect(press('Tab')).toBe(false)
  expect(completer.shown).toBeNull()
  type('Acce')
  press('ArrowDown')
  expect(press('Tab')).toBe(true)
  expect(replaceText).toHaveBeenCalledWith(expect.anything(), 0, 4, 'Accept')
})

test('sans gêner : ni composition, ni AltGr tenu, ni raccourci', () => {
  const { completer, type, press } = setup()
  type('{{')
  for (const [key, more] of [['Control', { ctrlKey: true }], ['AltGraph', { ctrlKey: true }], ['Enter', { isComposing: true }], ['ArrowDown', { altKey: true }]] as const) expect(press(key, more)).toBe(false)
  expect(completer.shown).toMatchObject({ active: 0 })
  // Ctrl+Entrée envoie ce qui est écrit.
  expect(press('Enter', { ctrlKey: true })).toBe(false)
  expect(completer.shown).toBeNull()
  expect(replaceText).not.toHaveBeenCalled()
})

test('à la demande : Ctrl+Espace partout, flèche bas dans un en-tête', () => {
  const plain = setup()
  expect(plain.press('ArrowDown')).toBe(false)
  expect(plain.press(' ', { ctrlKey: true })).toBe(true)
  expect(plain.completer.shown?.options).toHaveLength(20)
  const header = setup('header-value:Connection')
  expect(header.press('ArrowDown')).toBe(true)
  expect(header.completer.shown).toMatchObject({ active: 0, options: [{ text: 'keep-alive' }, { text: 'close' }] })
})
