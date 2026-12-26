// Toute copie passe par Rust : lui seul peut l'exclure de l'historique et de la synchronisation en ligne de Windows.

import { Facet } from '@codemirror/state'
import { EditorView } from '@codemirror/view'
import type { Workspace } from './state/workspace.svelte'

/** Vue qui se copie elle-même : elle ne contient pas tout ce qui est sélectionné. */
export const copyWith = Facet.define<() => void>()

function selected(target: EventTarget | null): string {
  if (target instanceof HTMLInputElement || target instanceof HTMLTextAreaElement) {
    // Comme le navigateur : un mot de passe ne se copie pas.
    return target.type === 'password' ? '' : target.value.slice(target.selectionStart ?? 0, target.selectionEnd ?? 0)
  }
  const view = target instanceof HTMLElement ? EditorView.findFromDOM(target) : null
  if (!view) return getSelection()?.toString() ?? ''
  // CodeMirror n'affiche qu'une partie du texte : lire la sélection dans son document, pas dans la page.
  const { state } = view
  return state.selection.ranges.map((range) => state.sliceDoc(range.from, range.to)).join('\n')
}

/** Pour les événements `copy` et `cut`, en phase de capture. */
export function onCopy(ws: Workspace, event: ClipboardEvent) {
  event.preventDefault()
  event.stopPropagation()
  const view = event.target instanceof HTMLElement ? EditorView.findFromDOM(event.target) : null
  const [copy] = view?.state.facet(copyWith) ?? []
  if (copy) return copy()
  const text = selected(event.target)
  if (!text) return
  void ws.attempt(ws.api.clipboardWrite({ text, sensitive: ws.doc?.content.type === 'text' }))
  if (event.type === 'cut') document.execCommand('delete')
}
