// Endroit fautif d'un texte, dans l'éditeur : souligné, et repéré dans la marge.

import { RangeSet, StateEffect, StateField, type Text } from '@codemirror/state'
import { Decoration, type DecorationSet, EditorView, GutterMarker, gutterLineClass } from '@codemirror/view'
import type { Failure } from './api'

/** À partir de 1. Colonne `null` : toute la ligne. */
export type Fault = { line: number; column: number | null }

/** Position citée par une erreur de syntaxe, `null` si elle n'en porte pas. */
export function faultOf(failure: Failure | null, isPrecise = true): Fault | null {
  const line = Number(failure?.params.line) || 0
  return line ? { line, column: isPrecise ? Number(failure?.params.column) || null : null } : null
}

export const setFault = StateEffect.define<Fault | null>()

class FaultyNumber extends GutterMarker {
  override elementClass = 'cm-faulty-number'
}
const faultyNumber = new FaultyNumber()

/** Passage à souligner : le mot fautif, ou le seul caractère après lequel il manque quelque chose. */
export function placeOf(doc: Text, { line, column }: Fault): { from: number; to: number } {
  const { from, to, text } = doc.line(Math.min(Math.max(1, line), doc.lines))
  if (column === null) return { from: from + text.length - text.trimStart().length, to }
  // Le cœur compte des caractères, l'éditeur des unités UTF-16.
  const start = Math.min([...text].slice(0, column - 1).join('').length, text.length)
  const word = text.slice(start).match(/^[^\s,:{}[\]]+/)?.[0].length ?? 1
  return { from: from + start, to: Math.min(to, from + start + word) }
}

const marksOf = (doc: Text, fault: Fault | null): DecorationSet => {
  if (!fault || fault.line > doc.lines) return Decoration.none
  const { from, to } = placeOf(doc, fault)
  return to > from ? Decoration.set(Decoration.mark({ class: 'cm-faulty' }).range(from, to)) : Decoration.none
}

export const faultMarks = StateField.define<{ marks: DecorationSet; line: number | null }>({
  create: () => ({ marks: Decoration.none, line: null }),
  update(value, transaction) {
    for (const effect of transaction.effects) {
      if (!effect.is(setFault)) continue
      const isInside = effect.value && effect.value.line <= transaction.state.doc.lines
      return { marks: marksOf(transaction.state.doc, effect.value), line: isInside ? transaction.state.doc.line(effect.value!.line).from : null }
    }
    if (!transaction.docChanged) return value
    return { marks: value.marks.map(transaction.changes), line: value.line === null ? null : transaction.changes.mapPos(value.line) }
  },
  provide: (field) => [
    EditorView.decorations.from(field, (value) => value.marks),
    gutterLineClass.compute([field], (state) => {
      const { line } = state.field(field)
      return line === null ? RangeSet.empty : RangeSet.of(faultyNumber.range(state.doc.lineAt(line).from))
    }),
  ],
})
