// Clavier d'une réponse affichée par portions : CodeMirror ne connaît que les rangées chargées, ses propres commandes
// s'arrêteraient au bord.

import { cursorCharLeft, cursorCharRight, cursorGroupLeft, cursorGroupRight, cursorLineBoundaryLeft, cursorLineBoundaryRight, selectCharLeft, selectCharRight, selectGroupLeft, selectGroupRight, selectLineBoundaryLeft, selectLineBoundaryRight } from '@codemirror/commands'
import { type Command, type KeyBinding, keymap } from '@codemirror/view'
import type { RowsViewer } from './rows'

/** Fin d'une rangée dont la longueur n'est pas connue : Rust et l'éditeur la ramènent dans les bornes. */
export const ROW_END = 1_000_000_000

const WITHIN_ROW: Array<[key: string, move: Command, select: Command]> = [
  ['ArrowLeft', cursorCharLeft, selectCharLeft],
  ['ArrowRight', cursorCharRight, selectCharRight],
  ['Mod-ArrowLeft', cursorGroupLeft, selectGroupLeft],
  ['Mod-ArrowRight', cursorGroupRight, selectGroupRight],
  ['Home', cursorLineBoundaryLeft, selectLineBoundaryLeft],
  ['End', cursorLineBoundaryRight, selectLineBoundaryRight],
]

export function cursorKeys(rows: RowsViewer) {
  const by = (key: string, step: () => number): KeyBinding => {
    const run = (isExtending: boolean) => () => {
      const { row, start } = rows.head
      rows.goTo({ row: row + step(), start }, isExtending)
      return true
    }
    return { key, run: run(false), shift: run(true) }
  }
  const page = (key: string, direction: -1 | 1): KeyBinding => {
    const run = (isExtending: boolean) => () => {
      const { row, start } = rows.head
      // L'écran avance d'autant que le curseur : il ne saute pas d'un bord à l'autre.
      rows.scrollBy(direction * rows.page)
      rows.goTo({ row: row + direction * rows.page, start }, isExtending)
      return true
    }
    return { key, run: run(false), shift: run(true) }
  }
  const to = (key: string, place: () => { row: number; start: number }): KeyBinding => {
    const run = (isExtending: boolean) => () => {
      rows.goTo(place(), isExtending)
      return true
    }
    return { key, run: run(false), shift: run(true) }
  }
  /** Curseur laissé hors de l'écran par la molette : y revenir avant de le bouger. */
  const near =
    (command: Command): Command =>
    (view) => {
      if (rows.isCursorLoaded) return command(view)
      void rows.reveal().then(() => command(view))
      return true
    }
  return keymap.of([
    by('ArrowUp', () => -1),
    by('ArrowDown', () => 1),
    page('PageUp', -1),
    page('PageDown', 1),
    to('Mod-Home', () => ({ row: 0, start: 0 })),
    to('Mod-End', () => ({ row: rows.lastRow, start: ROW_END })),
    ...WITHIN_ROW.map(([key, move, select]): KeyBinding => ({ key, run: near(move), shift: near(select) })),
    {
      key: 'Mod-a',
      run: () => {
        rows.selectAll()
        return true
      },
    },
  ])
}
