// Variables et leur remplacement, pour le faux cœur.

import type { FileVariable } from '../index'
import type { Missing, Origin, Place, Variable } from '../types'
import { MASK } from '../../template'
import { employedAt, textOf } from '../../variables'

export type Scope = { origin: Origin; variables: Array<FileVariable>; secret: (name: string) => string | undefined }
type Found = { value: string | null; secret: boolean; origin: Origin }

/** Les portées vont de la plus forte à la plus faible. */
export class Scopes {
  readonly scopes: Array<Scope>
  answers = new Map<string, string>()
  readonly missing = new Map<string, Missing>()
  /** Partie de la requête en cours de lecture : où sert une variable sans valeur. `null` : le proxy. */
  place: Place | null = 'address'
  constructor(scopes: Array<Scope>) {
    this.scopes = scopes
  }

  #levels(name: string): Array<Found> {
    return this.scopes.flatMap((scope) => {
      const declared = scope.variables[employedAt(scope.variables, name)]
      if (!declared) return []
      const value = declared.secret ? (scope.secret(name) ?? null) : textOf(declared)
      return [{ value, secret: Boolean(declared.secret), origin: scope.origin }]
    })
  }

  list(): Array<Variable> {
    const names = [...new Set(this.scopes.flatMap((scope) => scope.variables.filter((variable) => variable.disabled !== true).map((variable) => String(variable.name))))]
    return names.sort().map((name) => {
      const [first, ...weaker] = this.#levels(name) as [Found, ...Array<Found>]
      return {
        name,
        value: first.secret ? null : first.origin.level === 'global' ? first.value : this.render(first.value ?? '', MASK),
        written: first.secret ? null : (first.value ?? ''),
        secret: first.secret,
        missing: first.value === null,
        origin: first.origin,
        shadows: weaker.map((level) => level.origin),
      }
    })
  }

  /** `mask` : texte mis à la place d'un secret. Sans lui, la vraie valeur. */
  render(text: string, mask?: string, depth = 0): string {
    return text.replace(/\{\{([^{}]*)\}\}/g, (written, raw: string) => {
      const name = raw.trim()
      const [found] = this.#levels(name)
      if (!found && name.startsWith('?') && this.answers.has(name)) return this.answers.get(name)!
      if (!found || found.value === null) {
        const usedIn = [...new Set([...(this.missing.get(name)?.usedIn ?? []), ...(this.place ? [this.place] : [])])]
        this.missing.set(name, { name, secret: found?.secret ?? false, origin: found?.origin ?? null, elsewhere: [], usedIn })
        return written
      }
      if (found.secret) return mask ?? found.value
      if (found.origin.level === 'global') return found.value
      return depth < 10 ? this.render(found.value, mask, depth + 1) : found.value
    })
  }
}
