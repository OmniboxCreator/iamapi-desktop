// Gestes sur les collections et sur ce qu'elles contiennent : arbre et environnements.

import type { Collection, CollectionId, NewItem, RelPath } from '../api'
import { plural, t } from '../i18n.svelte'
import { type Drop, dropOn, neighborMove, parentOf, type Refusal, relocated, rowKey, type TreeRow } from '../tree'
import { cancelChoice } from './dialogs.svelte'
import type { Workspace } from './workspace.svelte'

/** Élément désigné par un geste : une ligne de l'arbre, un environnement. */
export type ItemRef = { collection: CollectionId; path: RelPath; name: string }

// ---- Collections

/** Rend la collection ouverte, `null` si l'utilisateur renonce. */
export async function openCollection(ws: Workspace): Promise<Collection | null> {
  return added(ws, await ws.attempt(ws.api.collectionOpen()))
}

/** Rend la collection créée, `null` si l'utilisateur renonce. */
export async function createCollection(ws: Workspace): Promise<Collection | null> {
  const name = await askName(ws, t('ui.collection.create'), t('ui.action.create'))
  const collection = name ? added(ws, await ws.attempt(ws.api.collectionCreate({ name }))) : null
  if (collection) ws.say('ui.collection.created', { name: collection.name })
  return collection
}

/** Une réponse et un événement n'arrivent pas toujours dans l'ordre : elle est dans l'arbre avant qu'on y range une requête. */
function added(ws: Workspace, collection: Collection | null): Collection | null {
  if (!collection) return null
  if (!ws.collections.some(({ id }) => id === collection.id)) ws.collections = [...ws.collections, collection]
  reveal(ws, collection.id, '')
  return collection
}

/** Déplie ce dossier et ceux qui y mènent. */
export function reveal(ws: Workspace, collection: CollectionId, folder: RelPath) {
  for (let path = folder; ; path = parentOf(path)) {
    ws.layout.expanded.add(rowKey(collection, path))
    if (!path) break
  }
  ws.layout.changed()
}

export async function closeCollection(ws: Workspace, collection: CollectionId) {
  for (const tab of ws.tabs.inside(collection)) if (!(await ws.close(tab.doc))) return
  if ((await ws.attempt(ws.api.collectionClose({ collection }).then(() => true))) === null) return
  // « Derniers envois » a pu en rouvrir un entre les deux : son document est parti avec elle.
  for (const tab of ws.tabs.inside(collection)) await ws.discard(tab.doc)
  forgetCollection(ws, collection)
}

/** Elle n'est plus ouverte dans le cœur, et ses onglets sont fermés. */
export function forgetCollection(ws: Workspace, collection: CollectionId) {
  if (ws.cut?.collection === collection) ws.cut = null
  ws.collections = ws.collections.filter((other) => other.id !== collection)
  ws.trees.delete(collection)
}

// ---- Créer, renommer, dupliquer

/** Un nom vide se refuse partout avec cette phrase. */
export const nameless = (name: string) => (name.trim() ? '' : t('ui.item.nameless'))

/** Le menu et `extends` ne connaissent un environnement que par son nom : deux homonymes ne se distingueraient plus. */
function takenBy(ws: Workspace, collection: CollectionId, name: string, own: RelPath | null = null): string {
  const environments = ws.collections.find((other) => other.id === collection)?.environments ?? []
  const other = environments.find((environment) => environment.path !== own && environment.name.toLowerCase() === name.toLowerCase())
  return other ? t('ui.environment.taken', { name: other.name }) : ''
}

function askName(ws: Workspace, title: string, confirm: string, refuse: (name: string) => string = () => ''): Promise<string | null> {
  return ws.dialogs.askText({
    title,
    input: { label: t('ui.item.name'), value: '', check: (name) => nameless(name) || refuse(name) },
    choices: [cancelChoice(), { id: 'ok', label: confirm, style: 'strong', keys: ['Enter'] }],
    initial: 'ok',
  })
}

/** Crée puis ouvre, sauf un dossier : on y ajoute d'abord des requêtes. Rend son chemin. */
export async function createItem(ws: Workspace, collection: CollectionId, parent: RelPath, kind: NewItem): Promise<RelPath | null> {
  const name = await askName(ws, t(`ui.item.new_${kind}`), t('ui.action.create'), (typed) => (kind === 'environment' ? takenBy(ws, collection, typed) : ''))
  if (!name) return null
  const path = await ws.attempt(ws.api.itemCreate({ collection, parent, after: null, kind, name }))
  if (path === null) return null
  if (kind !== 'environment') {
    reveal(ws, collection, parent)
    await ws.loadTree(collection)
  }
  if (kind !== 'folder') await ws.open(collection, path, false)
  return path
}

/** Pourquoi cet élément ne peut pas prendre ce nom. Vide : il le peut. */
export function renameRefusal(ws: Workspace, { collection, path }: ItemRef, name: string): string {
  const isEnvironment = ws.collections.some((other) => other.id === collection && other.environments.some((environment) => environment.path === path))
  return isEnvironment ? takenBy(ws, collection, name, path) : ''
}

/** Les gestes de l'arbre rendent le chemin où continuer, `null` s'ils n'ont rien changé. */
export async function renameItem(ws: Workspace, item: ItemRef, name: string): Promise<RelPath | null> {
  const { collection, path, name: before } = item
  if (!name || name === before) return null
  const taken = renameRefusal(ws, item, name)
  if (taken) {
    ws.dialogs.fail(taken)
    return null
  }
  await ws.documents.flushAll().catch(() => {})
  const to = await ws.attempt(ws.api.itemRename({ collection, path, name }))
  if (to === null) return null
  await arrive(ws, collection, path, to)
  return to
}

/** Une fois l'arbre relu : plus tôt, l'ancien dossier se replierait le temps de la lecture. */
async function arrive(ws: Workspace, collection: CollectionId, from: RelPath, to: RelPath) {
  await ws.loadTree(collection)
  if (from === to) return
  ws.sends.relocate(collection, from, to)
  ws.series.relocate(ws.tabs.inside(collection).map(({ doc }) => doc), from, to)
  ws.layout.relocate(collection, from, to)
  if (ws.previousEnvironment.get(collection) === from) ws.previousEnvironment.set(collection, to)
  if (ws.cut?.collection === collection) ws.cut = { collection, path: relocated(ws.cut.path, from, to) }
}

export async function duplicateItem(ws: Workspace, { collection, path }: ItemRef): Promise<RelPath | null> {
  const copy = path ? await ws.attempt(ws.api.itemDuplicate({ collection, path })) : null
  if (copy !== null) ws.dialogs.announce(t('ui.item.duplicated'))
  return copy
}

// ---- Déplacer

async function moveTo(ws: Workspace, { collection, path }: ItemRef, parent: RelPath, after: RelPath | null): Promise<RelPath | null> {
  await ws.documents.flushAll().catch(() => {})
  const to = await ws.attempt(ws.api.itemMove({ collection, path, parent, after }))
  if (to === null) return null
  await arrive(ws, collection, path, to)
  return to
}

/** D'un cran parmi ses voisins de même sorte. */
export async function moveItem(ws: Workspace, row: TreeRow, step: -1 | 1): Promise<RelPath | null> {
  const move = neighborMove(ws.rows, row, step)
  if (!move) return null
  const to = await moveTo(ws, row, parentOf(row.path), move.after)
  if (to !== null) ws.dialogs.announce(t('ui.table.moved', { position: move.position, total: move.total }))
  return to
}

/** Là où il a été lâché ou collé. */
export async function dropItem(ws: Workspace, moved: ItemRef, { parent, after }: Pick<Drop, 'parent' | 'after'>): Promise<RelPath | null> {
  const to = await moveTo(ws, moved, parent, after)
  if (to === null) return null
  reveal(ws, moved.collection, parent)
  const folder = ws.rows.find((row) => row.key === rowKey(moved.collection, parent))
  ws.say('ui.item.moved', { name: moved.name, folder: folder?.name ?? '' })
  return to
}

export function uncut(ws: Workspace) {
  ws.cut = null
  ws.say('ui.item.uncut')
}

export function cutItem(ws: Workspace, { collection, path, name }: ItemRef) {
  ws.cut = { collection, path }
  ws.say('ui.item.cut', { name })
}

/** Où irait l'élément coupé, collé sur cette ligne : dans un dossier, ou après une requête. */
export function pastePlace(ws: Workspace, target: TreeRow): { moved: TreeRow; place: Drop | Refusal | null } | null {
  const { cut } = ws
  const rows = cut ? ws.rows : []
  const moved = rows.find((row) => row.key === rowKey(cut!.collection, cut!.path))
  return moved ? { moved, place: dropOn(rows, moved, target, target.expanded === null ? 1 : 0.5) } : null
}

export async function pasteItem(ws: Workspace, target: TreeRow): Promise<RelPath | null> {
  const paste = pastePlace(ws, target)
  if (!paste) return null
  const { moved, place } = paste
  if (!place || 'refused' in place) {
    ws.dialogs.fail(t(place?.refused ?? 'ui.tree.already_there', { name: moved.name }))
    return null
  }
  const to = await dropItem(ws, moved, place)
  if (to !== null) ws.cut = null
  return to
}

// ---- Corbeille

/** Vrai si l'élément est à la corbeille. `text` : ce qu'il contient. */
async function trash(ws: Workspace, { collection, path, name }: ItemRef, text = ''): Promise<boolean> {
  const answer = await ws.dialogs.askMore({
    title: t('ui.trash.title', { name }),
    text: [text, t('ui.trash.text')].filter(Boolean).join(' '),
    option: t('ui.trash.forget'),
    choices: [cancelChoice(), { id: 'trash', label: t('ui.trash.confirm'), style: 'strong' }],
    initial: 'cancel',
    warning: 'alert',
  })
  if (answer?.choice !== 'trash') return false
  const inside = ws.tabs.inside(collection, path)
  const done = await ws.attempt(ws.api.itemTrash({ collection, path, forgetSecrets: answer.isChecked }).then(() => true))
  if (!done) return false
  for (const tab of inside) await ws.discard(tab.doc)
  await ws.loadTree(collection)
  return true
}

export async function trashItem(ws: Workspace, row: TreeRow) {
  if (!row.path) return false
  // Pages et scripts compris : ils partent aussi.
  const inside = ws.rows.filter((other) => other.collection === row.collection && other.kind !== 'folder' && other.path.startsWith(`${row.path}/`))
  return trash(ws, row, row.kind === 'folder' ? plural('ui.trash.folder', inside.length) : '')
}
export const trashEnvironment = (ws: Workspace, environment: ItemRef) => trash(ws, environment, t('ui.trash.environment'))
