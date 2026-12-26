import { expect, test } from 'vitest'
import { failureText } from '../i18n.svelte'
import { failureOf } from './failure'

test('un rejet de Tauri ou une exception a un texte, comme une erreur du cœur', () => {
  expect(failureText(failureOf('Command request_send not found'))).toContain('Command request_send not found')
  expect(failureText(failureOf(new TypeError('x is undefined')))).toContain('x is undefined')
  expect(failureText(failureOf(undefined))).not.toBe('')
  const known = { code: 'ui.cancelled', params: {}, field: null }
  expect(failureOf(known)).toBe(known)
})
