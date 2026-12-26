import { expect, test } from 'vitest'
import { recognize } from './shortcuts'

const press = (key: string, code: string, modifiers = '') =>
  recognize({ key, code, ctrlKey: modifiers.includes('c'), shiftKey: modifiers.includes('s'), altKey: modifiers.includes('a'), metaKey: false })

test('raccourcis courants', () => {
  expect(press('Enter', 'Enter', 'c')?.shortcut).toBe('send')
  expect(press('S', 'KeyS', 'c')?.shortcut).toBe('save')
  expect(press('F6', 'F6', 's')?.shortcut).toBe('previousPane')
  expect(press('s', 'KeyS')).toBeNull()
  expect(press(',', 'KeyM', 'c')?.shortcut).toBe('settings')
  expect(press('C', 'KeyC', 'cs')?.shortcut).toBe('cookies')
  expect(press('c', 'KeyC', 'c')).toBeNull()
  expect(press('N', 'KeyN', 'cs')).toBeNull()
})

test('AltGr, soit Ctrl et Alt sous Windows, ne déclenche rien', () => {
  expect(press('€', 'KeyE', 'ca')).toBeNull()
})

test('clavier français : chiffres sans Maj, zoom sur la touche du 6', () => {
  expect(press('&', 'Digit1', 'c')).toEqual({ shortcut: 'tab', tab: 1 })
  expect(press('à', 'Digit0', 'c')?.shortcut).toBe('zoomReset')
  expect(press('-', 'Digit6', 'c')?.shortcut).toBe('zoomOut')
  expect(press('+', 'Equal', 'cs')?.shortcut).toBe('zoomIn')
})
