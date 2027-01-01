// Exécution en série : ce que l'on choisit de jouer, dans quel ordre, et les lignes du bilan. Fonctions pures.

import type { RelPath, SeriesEntry, SeriesItem } from './api'

export const SERIES_LIMITS = { iterations: { min: 1, max: 10_000 }, delay: { min: 0, max: 3_600_000 }, lanes: { min: 1, max: 20 } } as const
export type SeriesNumber = keyof typeof SERIES_LIMITS

/** Nombre entier permis à ce champ. `null` : autre chose. */
export function wholeOf(name: SeriesNumber, text: string): number | null {
  const { min, max } = SERIES_LIMITS[name]
  const value = /^\d+$/.test(text.trim()) ? Number(text) : NaN
  return value >= min && value <= max ? value : null
}

// ---- Quoi jouer

/** De `tags`, il en suffit d'une ; une étiquette de `without` l'emporte toujours. Même règle que `Filter`, dans `core::series`. */
export type SeriesFilter = { tags: Array<string>; without: Array<string>; testedOnly: boolean }

export const isKept = ({ tags, tested }: SeriesItem, filter: SeriesFilter) =>
  !tags.some((tag) => filter.without.includes(tag)) && (!filter.tags.length || tags.some((tag) => filter.tags.includes(tag))) && (tested || !filter.testedOnly)

/** `order` : `null` pour celui de l'arbre. Une requête qu'il ne cite pas encore se range après celle qui la précède dans l'arbre. */
export function inOrder(items: Array<SeriesItem>, order: Array<RelPath> | null): Array<SeriesItem> {
  if (!order) return items
  const known = new Map(items.map((item) => [item.path, item]))
  const sorted = order.flatMap((path) => known.get(path) ?? [])
  const placed = new Set(order)
  for (const [i, item] of items.entries()) {
    if (!placed.has(item.path)) sorted.splice(sorted.findIndex(({ path }) => path === items[i - 1]?.path) + 1, 0, item)
  }
  return sorted
}

/** `path` rangée juste avant ou juste après `target`. */
export function placed(paths: Array<RelPath>, path: RelPath, target: RelPath, side: 'before' | 'after'): Array<RelPath> {
  if (path === target) return paths
  const others = paths.filter((other) => other !== path)
  return others.toSpliced(others.indexOf(target) + (side === 'after' ? 1 : 0), 0, path)
}

// ---- Bilan

/** Réponse de statut 400 ou plus qu'aucun test n'a regardée : elle ne fait rien échouer. Comme `Report::unchecked`. */
export const isUnchecked = ({ outcome, status, checks }: SeriesEntry) => outcome === 'passed' && status !== null && status >= 400 && !checks.length

export type SeriesView = 'all' | 'failed' | 'unchecked'
/** `top` : place dans la liste, en pixels. */
export type SeriesLine = { entry: SeriesEntry; top: number }
/** Un échec, ou un statut que rien n'a vérifié, a une ligne de plus pour dire pourquoi. */
export const LINE = { plain: 28, told: 46 }
export const heightOf = (entry: SeriesEntry) => (entry.outcome === 'failed' || isUnchecked(entry) ? LINE.told : LINE.plain)

/** Lignes de deux hauteurs, dont seules les visibles se dessinent. Ne fait que grandir : une ligne de plus ne déplace pas les autres. */
export class SeriesLines {
  readonly list: Array<SeriesLine> = []
  height = 0

  push(entry: SeriesEntry) {
    this.list.push({ entry, top: this.height })
    this.height += heightOf(entry)
  }

  /** Rang de la ligne à cette hauteur ; la dernière si la liste finit avant. */
  at(top: number): number {
    let [low, high] = [0, this.list.length - 1]
    while (low < high) {
      const middle = Math.ceil((low + high) / 2)
      if (this.list[middle]!.top <= top) low = middle
      else high = middle - 1
    }
    return Math.max(0, low)
  }
}
