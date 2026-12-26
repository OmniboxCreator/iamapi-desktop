// Ce qui se pose sur les rangées d'une réponse : plis dans la marge, passages repliés, résultat de recherche.

import { type Extension, RangeSetBuilder, type Text } from '@codemirror/state'
import { Decoration, type DecorationSet, gutter, GutterMarker, WidgetType } from '@codemirror/view'
import type { Fold, Row } from './api'
import { plural, t } from './i18n.svelte'
import { ICONS } from './icons'

/** `foldOf` et `onfold` reçoivent le rang dans la portion chargée. */
export function foldGutter(foldOf: (index: number) => Fold | null, onfold: (index: number) => void): Extension {
  return gutter({
    class: 'cm-fold-gutter',
    lineMarker: (view, line) => {
      const fold = foldOf(view.state.doc.lineAt(line.from).number - 1)
      return fold ? new FoldMarker(fold.type === 'closed') : null
    },
    domEventHandlers: {
      click: (view, line) => {
        onfold(view.state.doc.lineAt(line.from).number - 1)
        return true
      },
    },
  })
}

export function rowMarks(doc: Text, rows: Array<Row>, match: { row: number; start: number; length: number } | null): DecorationSet {
  const marks = new RangeSetBuilder<Decoration>()
  for (const [i, row] of rows.entries()) {
    const line = doc.line(i + 1)
    if (match?.row === i) {
      const start = Math.min(line.to, line.from + match.start)
      const end = Math.min(line.to, start + match.length)
      if (end > start) marks.add(start, end, Decoration.mark({ class: 'cm-searchMatch cm-searchMatch-selected' }))
    }
    if (row.fold?.type === 'closed') marks.add(line.to, line.to, Decoration.widget({ widget: new Folded(row.fold.lines), side: 1 }))
  }
  return marks.finish()
}

const SVG = 'http://www.w3.org/2000/svg'

class FoldMarker extends GutterMarker {
  constructor(readonly isClosed: boolean) {
    super()
  }
  override eq(other: FoldMarker) {
    return other.isClosed === this.isClosed
  }
  override toDOM() {
    const button = document.createElement('span')
    button.className = this.isClosed ? 'fold closed' : 'fold'
    button.title = this.isClosed ? t('ui.response.unfold') : t('ui.response.fold')
    const icon = document.createElementNS(SVG, 'svg')
    icon.setAttribute('viewBox', '0 0 16 16')
    icon.append(document.createElementNS(SVG, 'path'))
    icon.firstElementChild!.setAttribute('d', ICONS.right)
    button.append(icon)
    return button
  }
}

class Folded extends WidgetType {
  constructor(readonly lines: number) {
    super()
  }
  override eq(other: Folded) {
    return other.lines === this.lines
  }
  override toDOM() {
    const label = document.createElement('span')
    label.className = 'folded'
    label.textContent = plural('ui.count.lines', this.lines)
    return label
  }
}
