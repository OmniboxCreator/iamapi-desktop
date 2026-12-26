// Curseur et sélection du champ où l'on tape, simple champ ou éditeur : une seule façon de les lire et d'y écrire.

import { EditorView } from '@codemirror/view'
import { isEditor } from './focus'
import { placeholders } from './template'

/** Champs qui rendent des `{{…}}`. Un nom de variable, lui, n'en rend pas. */
export const isRendering = (element: Element | null): element is HTMLElement =>
  (element instanceof HTMLInputElement && element.closest('.variable-field') !== null && element.dataset.suggest !== 'none') || isEditor(element)

export type Caret = {
  element: HTMLElement
  /** Texte autour du curseur : le champ entier, ou un morceau de sa ligne. */
  text: string
  caret: number
  /** Position de `text` dans le document. */
  base: number
}

/** De quoi reconnaître une référence, sans copier une ligne de plusieurs Mo. */
const AROUND = 500

/** `null` : rien à compléter ici, ou plusieurs caractères sont sélectionnés. */
export function caretOf(element: Element | null): Caret | null {
  if (!isRendering(element)) return null
  if (element instanceof HTMLInputElement) {
    const { value, selectionStart, selectionEnd } = element
    return selectionStart === selectionEnd ? { element, text: value, caret: selectionStart ?? value.length, base: 0 } : null
  }
  const state = EditorView.findFromDOM(element)?.state
  if (!state?.selection.main.empty) return null
  const { head } = state.selection.main
  const line = state.doc.lineAt(head)
  const base = Math.max(line.from, head - AROUND)
  return { element, text: state.sliceDoc(base, Math.min(line.to, head + AROUND)), caret: head - base, base }
}

/** Remplace un passage, comme si l'utilisateur l'avait tapé : Ctrl+Z le reprend. */
export function replaceText(element: HTMLElement, from: number, to: number, insert: string) {
  if (!(element instanceof HTMLInputElement)) {
    const view = EditorView.findFromDOM(element)
    return view?.dispatch({ changes: { from, to, insert }, selection: { anchor: from + insert.length }, userEvent: 'input.complete', scrollIntoView: true })
  }
  element.focus()
  element.setSelectionRange(from, to)
  if (document.execCommand('insertText', false, insert)) return
  element.setRangeText(insert, from, to, 'end')
  element.dispatchEvent(new InputEvent('input', { bubbles: true }))
}

/** Place d'un caractère à l'écran. D'un champ masqué, on ne connaît que le champ. */
export function placeOf(element: HTMLElement, at: number): DOMRect {
  if (!(element instanceof HTMLInputElement)) {
    const found = EditorView.findFromDOM(element)?.coordsAtPos(at)
    return found ? new DOMRect(found.left, found.top, 1, found.bottom - found.top) : element.getBoundingClientRect()
  }
  const box = element.getBoundingClientRect()
  const layer = element.parentElement?.querySelector('.layer .text')
  if (!layer) return box
  const walker = document.createTreeWalker(layer, NodeFilter.SHOW_TEXT)
  let left = at
  for (let node = walker.nextNode(); node; node = walker.nextNode()) {
    const { length } = node as Text
    if (left > length) {
      left -= length
      continue
    }
    const range = document.createRange()
    range.setStart(node, left)
    const { left: x } = range.getBoundingClientRect()
    return new DOMRect(Math.min(Math.max(x, box.left), box.right), box.top, 1, box.height)
  }
  return box
}

export type Selected = {
  element: HTMLElement
  text: string
  to: number
  /** Écrit à sa place. Faux : le champ a disparu, ou ce passage n'y est plus. */
  replace: (insert: string) => boolean
}

/** Variable où est le curseur de texte. */
export function variableAt(element: Element | null): string | null {
  const found = caretOf(element)
  return (found && placeholders(found.text).find(({ start, end }) => found.caret > start && found.caret < end)?.name) || null
}

/** Au-delà, ce n'est plus une valeur que l'on nomme. */
const LONGEST = 10_000

/** Passage sélectionné d'un champ qui rend des `{{…}}`. `null` : rien, ou une saisie masquée. */
export function selectionOf(element: Element | null): Selected | null {
  if (!isRendering(element)) return null
  if (element instanceof HTMLInputElement) {
    const { selectionStart: from, selectionEnd: to, type, value } = element
    if (type === 'password' || from === null || to === null || from === to || to - from > LONGEST) return null
    const text = value.slice(from, to)
    return { element, text, to, replace: (insert) => element.isConnected && element.value.slice(from, to) === text && (replaceText(element, from, to, insert), true) }
  }
  const view = EditorView.findFromDOM(element)
  const { from, to, empty } = view!.state.selection.main
  if (empty || to - from > LONGEST) return null
  const text = view!.state.sliceDoc(from, to)
  return { element, text, to, replace: (insert) => element.isConnected && view!.state.sliceDoc(from, to) === text && (replaceText(element, from, to, insert), true) }
}
