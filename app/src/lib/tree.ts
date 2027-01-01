// Lignes visibles de l'arbre, pour toutes les collections ouvertes. Fonctions pures.

import type { Collection, CollectionId, Failure, NodeKind, RelPath, TreeNode } from './api'

export type TreeRow = {
  /** Collection et chemin : reste le même quand la liste change. */
  key: string
  collection: CollectionId
  /** Vide : la collection elle-même. */
  path: RelPath
  name: string
  kind: NodeKind | 'collection'
  method: string
  address: string
  /** Méthode, nom et adresse sans accents ni casse, préparés une fois : le filtre passe sur 10 000 lignes à chaque lettre. */
  search: string
  failure: Failure | null
  /** À partir de 1, comme `aria-level`. */
  level: number
  position: number
  siblings: { count: number }
  /** `null` : ne se déplie pas. */
  expanded: boolean | null
  /** Requêtes contenues, à tous les niveaux. */
  count: number
}

export type Branch = { collection: Collection; nodes: Array<TreeNode> }

export const rowKey = (collection: CollectionId, path: RelPath) => `${collection}\n${path}`

/** Comparaison sans accents ni casse. */
export const plain = (text: string) => (/^[ -~]*$/.test(text) ? text : text.normalize('NFD').replace(/\p{M}/gu, '')).toLowerCase()

/** Ni un dossier, ni une page, ni un script seul : « Exécuter » le jouerait. */
export const isRequest = (kind: TreeRow['kind']) => !['collection', 'folder', 'app', 'script'].includes(kind)
const isContainer = (row: Pick<TreeRow, 'kind'>) => row.kind === 'folder' || row.kind === 'collection'

/** Requête trouvée par sa seule adresse : ce qu'il faut en montrer, avant, dans et après `wanted` (passé par `plain`). */
export function inAddress({ method, name, address }: Pick<TreeRow, 'method' | 'name' | 'address'>, wanted: string): [string, string, string] | null {
  const at = wanted && !plain(`${method} ${name}`).includes(wanted) ? plain(address).indexOf(wanted) : -1
  if (at < 0) return null
  // Le serveur, presque toujours le même, n'aide pas à choisir.
  const server = address.match(/^\{\{[^{}]*\}\}/)?.[0].length ?? 0
  const start = at >= server ? server : 0
  const isFar = at - start > 8
  return [isFar ? `…${address.slice(at - 3, at)}` : address.slice(start, at), address.slice(at, at + wanted.length), address.slice(at + wanted.length)]
}

/** Toutes les lignes, dans l'ordre, sans tenir compte du filtre ni des dossiers repliés. */
export function allRows(branches: Array<Branch>): Array<TreeRow> {
  const rows: Array<TreeRow> = []
  const row = (collection: Collection, node: TreeNode | null, level: number): TreeRow => ({
    key: rowKey(collection.id, node?.path ?? ''),
    collection: collection.id,
    path: node?.path ?? '',
    name: node?.name ?? collection.name,
    kind: node?.kind ?? 'collection',
    method: node?.method ?? '',
    address: node?.address ?? '',
    search: plain(`${node?.method ?? ''} ${node?.name ?? collection.name} ${node?.address ?? ''}`),
    failure: node ? node.failure : collection.state.type === 'unreachable' ? collection.state.failure : null,
    level,
    position: 0,
    siblings: { count: 0 },
    expanded: null,
    count: 0,
  })
  for (const { collection, nodes } of branches) {
    const parents = [row(collection, null, 1)]
    rows.push(parents[0]!)
    for (const node of nodes) {
      const level = node.depth + 1
      const added = row(collection, node, level)
      rows.push(added)
      parents.length = Math.min(parents.length, level - 1)
      if (isContainer(added)) parents[level - 1] = added
      else if (isRequest(added.kind)) for (const parent of parents) if (parent) parent.count++
    }
  }
  return rows
}

/** Lignes gardées par le filtre : ce qui correspond, ses parents, et tout le contenu d'un dossier trouvé par son nom. */
function matching(rows: Array<TreeRow>, filter: string): Array<TreeRow> {
  const wanted = plain(filter.trim())
  if (!wanted) return rows
  const kept = new Set<TreeRow>()
  let inside = Infinity
  const parents: Array<TreeRow> = []
  for (const row of rows) {
    parents.length = Math.min(parents.length, row.level - 1)
    if (row.level <= inside) inside = Infinity
    const found = row.search.includes(wanted)
    if (found || inside !== Infinity) {
      kept.add(row)
      for (const parent of parents) if (parent) kept.add(parent)
    }
    if (isContainer(row)) {
      parents[row.level - 1] = row
      if (found) inside = Math.min(inside, row.level)
    }
  }
  return rows.filter((row) => kept.has(row))
}

/** Lignes à montrer, avec leur rang parmi leurs voisines. Pendant une recherche, tout est déplié. */
export function visibleRows(rows: Array<TreeRow>, expanded: ReadonlySet<string>, filter: string): Array<TreeRow> {
  const isFiltering = filter.trim() !== ''
  const out: Array<TreeRow> = []
  const groups: Array<{ count: number }> = []
  let hidden = Infinity
  for (const row of matching(rows, filter)) {
    if (row.level > hidden) continue
    const isOpen = isFiltering || expanded.has(row.key)
    hidden = isContainer(row) && !isOpen ? row.level : Infinity
    groups.length = Math.min(groups.length, row.level)
    const siblings = (groups[row.level - 1] ??= { count: 0 })
    siblings.count++
    out.push({ ...row, position: siblings.count, siblings, expanded: isContainer(row) ? isOpen : null })
  }
  return out
}

/** Chemin d'un élément une fois `from`, lui-même ou l'un de ses dossiers, arrivé en `to`. */
export const relocated = (path: RelPath, from: RelPath, to: RelPath): RelPath => (path === from || path.startsWith(`${from}/`) ? to + path.slice(from.length) : path)

export const parentOf = (path: RelPath): RelPath => path.split('/').slice(0, -1).join('/')

/** Place d'un élément déplacé d'un cran parmi ses voisins de même sorte, à partir de 1. `null` : déjà au bout. */
export function neighborMove(rows: Array<TreeRow>, row: TreeRow, step: -1 | 1): { after: RelPath | null; position: number; total: number } | null {
  const same = rows.filter(
    (other) =>
      other.collection === row.collection &&
      other.level === row.level &&
      parentOf(other.path) === parentOf(row.path) &&
      isContainer(other) === isContainer(row),
  )
  const at = same.findIndex((other) => other.key === row.key)
  if (!same[at + step]) return null
  const after = step === 1 ? same[at + 1] : same[at - 2]
  return { after: after?.path ?? null, position: at + step + 1, total: same.length }
}

// ---- Changer de place : au glisser, comme en collant

/** Ce qu'`itemMove` attend, et ce que l'écran en montre : un trait avant ou après la ligne `on`, ou ce dossier entouré. */
export type Drop = { parent: RelPath; after: RelPath | null; mark: 'before' | 'after' | 'inside'; on: string }
export type Refusal = { refused: 'ui.tree.other_collection' | 'ui.tree.into_itself' }

/**
 * Où va `moved`, lâché sur `target` ; `share` : hauteur du pointeur dans cette ligne, de 0 à 1. `null` : il y est déjà.
 * Les dossiers passent avant les requêtes : entre deux requêtes, un dossier n'a pas de place, il va donc dans le leur.
 * `rows` : toutes les lignes, même celles que cachent un filtre ou un dossier replié.
 */
export function dropOn(rows: Array<TreeRow>, moved: TreeRow, target: TreeRow, share: number): Drop | Refusal | null {
  if (target.collection !== moved.collection) return { refused: 'ui.tree.other_collection' }
  if (target.path.startsWith(`${moved.path}/`)) return { refused: 'ui.tree.into_itself' }
  if (target.key === moved.key) return null
  const kin = rows.filter((row) => row.collection === moved.collection && row.path !== '' && isContainer(row) === isContainer(moved))
  const kinIn = (folder: RelPath) => kin.filter((row) => parentOf(row.path) === folder)
  const [from, to] = [parentOf(moved.path), parentOf(target.path)]
  const inside = (folder: RelPath): Drop | null =>
    folder === from ? null : { parent: folder, after: kinIn(folder).at(-1)?.path ?? null, mark: 'inside', on: rowKey(moved.collection, folder) }

  if (isContainer(target)) {
    const isBetween = isContainer(moved) && target.path !== '' && (share < 1 / 3 || (share > 2 / 3 && !target.expanded))
    if (!isBetween) return inside(target.path)
  } else if (isContainer(moved)) return inside(to)

  const others = kinIn(to).filter((row) => row.key !== moved.key)
  const at = others.findIndex((row) => row.key === target.key)
  const after = others[share < 1 / 2 ? at - 1 : at]?.path ?? null
  const isThere = from === to && (kinIn(to)[kinIn(to).findIndex((row) => row.key === moved.key) - 1]?.path ?? null) === after
  return isThere ? null : { parent: to, after, mark: share < 1 / 2 ? 'before' : 'after', on: target.key }
}
