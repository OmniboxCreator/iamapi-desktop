import { beforeEach, expect, test, vi } from 'vitest'
import { onCopy } from './clipboard'
import type { Workspace } from './state/workspace.svelte'

class Field {
  type = 'text'
  value = 'abcdef'
  selectionStart = 1
  selectionEnd = 4
}
beforeEach(() => {
  vi.stubGlobal('HTMLInputElement', Field)
  vi.stubGlobal('HTMLTextAreaElement', class {})
  vi.stubGlobal('HTMLElement', class {})
})

function copyFrom(field: Field, contentType: 'text' | 'value') {
  const clipboardWrite = vi.fn()
  const ws = { doc: { content: { type: contentType } }, api: { clipboardWrite }, attempt: vi.fn() } as unknown as Workspace
  const event = { type: 'copy', target: field, preventDefault: vi.fn(), stopPropagation: vi.fn() }
  onCopy(ws, event as unknown as ClipboardEvent)
  expect(event.preventDefault).toHaveBeenCalled()
  return clipboardWrite.mock.calls.map(([args]) => args)
}

test('le texte d’un fichier, secrets en clair compris, est copié comme sensible', () => {
  expect(copyFrom(new Field(), 'text')).toEqual([{ text: 'bcd', sensitive: true }])
  expect(copyFrom(new Field(), 'value')).toEqual([{ text: 'bcd', sensitive: false }])
})

test('un mot de passe ne se copie pas', () => {
  expect(copyFrom(Object.assign(new Field(), { type: 'password' }), 'value')).toEqual([])
})
