// Lignes d'un tableau clé/valeur : en-têtes, paramètres, champs de formulaire.

import type { Entry } from './api'

/** Bruno écrit une description en texte simple ou sous la forme `{ content, type }`. */
export function descriptionOf(entry: Entry): string {
  const { description } = entry
  if (description && typeof description === 'object') return String((description as { content?: unknown }).content ?? '')
  return String(description ?? '')
}

export function describe<Row extends Entry>(entry: Row, text: string): Row {
  const { description, ...rest } = entry
  if (!text) return rest as Row
  const next = description && typeof description === 'object' ? { ...description, content: text } : text
  return { ...entry, description: next }
}

/**
 * Lignes d'un texte collé : `nom: valeur`, `nom=valeur` ou deux colonnes d'un tableur. `null` si le texte n'a pas
 * plusieurs lignes : il se colle alors dans le champ. Une ligne commencée par `#` ou `//` est désactivée.
 */
export function parsePasted(text: string): Array<Entry> | null {
  const lines = text.split(/\r?\n/).filter((line) => line.trim())
  if (lines.length < 2) return null
  return lines.map((line) => {
    const off = line.match(/^\s*(?:#|\/\/)\s*/)
    const pair = line.slice(off?.[0].length ?? 0)
    const [, name = pair, value = ''] = pair.match(/^([^\t]*)\t(.*)$/) ?? pair.match(/^(:?[^:=]*)[:=](.*)$/) ?? []
    return { name: name.trim(), value: value.trim(), ...(off && { disabled: true }) }
  })
}

/**
 * Repère de chaque ligne : son nom, et son rang parmi celles du même nom. Il ne change pas quand d'autres lignes bougent autour
 * d'elle.
 */
export function spotsOf(rows: ReadonlyArray<{ name?: unknown }>): Array<string> {
  const counts = new Map<string, number>()
  return rows.map((row) => {
    const name = String(row.name ?? '').trim().toLowerCase()
    const rank = counts.get(name) ?? 0
    counts.set(name, rank + 1)
    return `${name} ${rank}`
  })
}
export const spotOf = (rows: Array<Entry>, i: number): string => spotsOf(rows)[i]!

export function moved<Row>(rows: Array<Row>, from: number, to: number): Array<Row> {
  if (from === to || to < 0 || to >= rows.length) return rows
  const row = rows[from]!
  return rows.toSpliced(from, 1).toSpliced(to, 0, row)
}

/**
 * Clé de chaque ligne une fois le tableau changé par un autre que lui (`git pull`, adresse retapée) : celle de la ligne d'avant dont
 * elle est la suite, à son rang d'abord. Une neuve en reçoit une neuve : par le seul rang, une saisie en cours passerait à la ligne
 * arrivée au-dessus.
 */
export function rekeyed<Key>(before: ReadonlyArray<Entry>, keys: ReadonlyArray<Key>, after: ReadonlyArray<Entry>, fresh: () => Key): Array<Key> {
  const left = new Set(before.keys())
  const found = new Map<number, number>()
  const whole = (row: Entry) => JSON.stringify(row)
  const named = (row: Entry) => String(row.name ?? '').trim().toLowerCase()
  for (const say of [whole, named]) {
    const [was, now] = [before.map(say), after.map(say)]
    const claim = (at: number, from: number) => left.delete(from) && found.set(at, from)
    for (const at of now.keys()) if (!found.has(at) && left.has(at) && was[at] === now[at]) claim(at, at)
    for (const at of now.keys()) if (!found.has(at)) claim(at, [...left].find((from) => was[from] === now[at]) ?? -1)
  }
  // Aucune ligne en plus ni en moins : celles qui restent ont changé sur place.
  if (before.length === after.length) for (const at of after.keys()) if (!found.has(at) && left.has(at)) found.set(at, at)
  return after.map((_, at) => (found.has(at) ? keys[found.get(at)!]! : fresh()))
}

/** Rang actuel d'une ligne laissée le temps d'une attente, à sa place d'abord. `-1` : changée ou retirée depuis. */
export function foundAgain<Row>(rows: Array<Row>, row: Row, before: number): number {
  const wanted = JSON.stringify(row)
  return JSON.stringify(rows[before]) === wanted ? before : rows.findIndex((other) => JSON.stringify(other) === wanted)
}
