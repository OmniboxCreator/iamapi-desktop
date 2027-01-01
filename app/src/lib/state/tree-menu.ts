// Menu d'une ligne de l'arbre. Ce qui ne s'applique pas à cette ligne n'y figure pas.

import { t } from '../i18n.svelte'
import { neighborMove, type TreeRow } from '../tree'
import { lastImport, showLastImport, startImport } from './importing.svelte'
import { closeCollection, createItem, cutItem, pastePlace } from './items'
import { prepareSeries } from './series.svelte'
import type { MenuItem } from './popups.svelte'
import type { Workspace } from './workspace.svelte'

/** Gestes que l'arbre finit lui-même : il y garde le focus sur la bonne ligne. */
export type RowGestures = Record<'open' | 'edit' | 'rename' | 'duplicate' | 'paste' | 'up' | 'down' | 'trash', () => unknown>
type Entry = MenuItem & { run: () => unknown }

export function treeMenu(ws: Workspace, row: TreeRow, gestures: RowGestures): Array<Entry> {
  const state = ws.collections.find((collection) => collection.id === row.collection)?.state.type
  const close: Entry = { id: 'close', label: t('ui.collection.close'), run: () => closeCollection(ws, row.collection) }
  if (state === 'unreachable') return [{ id: 'retry', label: t('ui.action.try_again'), icon: 'retry', run: () => ws.retry(row.collection) }, close]

  const isContainer = row.expanded !== null
  const isPending = !row.path && (state === 'copied' || state === 'renewed')
  const isImported = !row.path && lastImport(ws)?.result?.collection === row.collection
  const place = pastePlace(ws, row)?.place
  const canMove = (step: -1 | 1) => row.path !== '' && neighborMove(ws.rows, row, step) !== null
  const add = (kind: 'request' | 'folder') => () => createItem(ws, row.collection, row.path, kind)
  return [
    ...(isPending ? [{ id: 'identify', label: t('ui.identity.answer_menu'), icon: 'lock' as const, run: () => ws.gate.ask({ about: 'collection', id: row.collection, isGesture: false }) }] : []),
    ...(isContainer
      ? [
          { id: 'request', label: t('ui.item.new_request'), icon: 'plus' as const, run: add('request') },
          { id: 'folder', label: t('ui.item.new_folder'), icon: 'folder' as const, run: add('folder') },
          ...(row.path ? [] : [{ id: 'environment', label: t('ui.item.new_environment'), icon: 'server' as const, run: () => createItem(ws, row.collection, '', 'environment') }]),
          { id: 'import', label: t('ui.import.here'), icon: 'download' as const, run: () => startImport(ws, { collection: row.collection, parent: row.path }) },
          ...(isImported ? [{ id: 'imported', label: t('ui.import.last'), icon: 'note' as const, run: () => showLastImport(ws) }] : []),
          { id: 'run', label: t('ui.series.menu'), icon: 'play' as const, run: () => prepareSeries(ws, row.collection, row.path) },
          { id: 'edit', label: t('ui.item.edit'), icon: 'edit' as const, keys: ['Alt', 'Enter'], run: gestures.edit },
        ]
      : [{ id: 'open', label: t('ui.item.open'), keys: ['Enter'], run: gestures.open }]),
    { id: 'rename', label: t('ui.action.rename'), keys: ['F2'], run: gestures.rename },
    ...(row.path
      ? [
          { id: 'duplicate', label: t('ui.item.duplicate'), keys: ['Control', 'D'], run: gestures.duplicate },
          { id: 'cut', label: t('ui.item.cut_do'), keys: ['Control', 'X'], run: () => cutItem(ws, row) },
        ]
      : []),
    ...(place && !('refused' in place) ? [{ id: 'paste', label: t('ui.item.paste'), keys: ['Control', 'V'], run: gestures.paste }] : []),
    ...(canMove(-1) ? [{ id: 'up', label: t('ui.table.up'), keys: ['Alt', '↑'], run: gestures.up }] : []),
    ...(canMove(1) ? [{ id: 'down', label: t('ui.table.down'), keys: ['Alt', '↓'], run: gestures.down }] : []),
    row.path ? { id: 'trash', label: t('ui.item.trash'), keys: ['Delete'], danger: true, run: gestures.trash } : close,
  ]
}
