// Une variable telle que le fichier la déclare : valeur simple, typée, en variantes, ou secrète. Fonctions pures ; la
// valeur d'un secret n'y passe jamais.

import type { FileVariable } from './api'
import { isObject } from './places'
import { placeholders } from './template'

type Typed = { type: string; data?: unknown }
export type Variant = { title?: unknown; selected?: boolean; value?: unknown }

const isTyped = (value: unknown): value is Typed => isObject(value)
export const variantsOf = ({ value }: FileVariable): Array<Variant> => (Array.isArray(value) ? value : [])
/** Rang de la variante employée : la choisie, sinon la première, comme dans le cœur. */
export const chosenVariant = (variable: FileVariable) => Math.max(0, variantsOf(variable).findIndex((variant) => variant?.selected))

/** Rang de la ligne que le cœur emploie sous ce nom : active, la dernière secrète, sinon la dernière. -1 : aucune. */
export function employedAt(variables: ReadonlyArray<FileVariable>, name: string): number {
  let at = -1
  // Une seule passe : le faux cœur la refait pour chacune de ses 1 000 variables.
  variables.forEach((variable, i) => {
    if (variable.name !== name || variable.disabled === true) return
    if (variable.secret || !variables[at]?.secret) at = i
  })
  return at
}

/** Lignes secrètes de ce nom, décochées comprises : le coffre n'a qu'une valeur pour toutes. */
export const secretsNamed = (variables: ReadonlyArray<FileVariable>, name: string) => variables.filter((variable) => variable.secret && String(variable.name ?? '') === name)

/** Valeur employée, sans son type ni ses variantes. */
const inner = (variable: FileVariable): unknown => (Array.isArray(variable.value) ? variantsOf(variable)[chosenVariant(variable)]?.value : variable.value)

export function textOf(variable: FileVariable): string {
  const value = inner(variable)
  return String((isTyped(value) ? value.data : value) ?? '')
}

/** Types que le cœur connaît, le texte d'abord, qui s'écrit sans type. */
export const TYPES = ['', 'number', 'boolean', 'object', 'null'] as const

/** `number`, `boolean`… Vide : un simple texte. */
export function typeOf(variable: FileVariable): string {
  if (variable.secret) return String(variable.type ?? '')
  const value = inner(variable)
  return isTyped(value) ? String(value.type ?? '') : ''
}

/** Une valeur simple se tape dans le champ ordinaire du tableau. */
export const isPlain = (variable: FileVariable) => !variable.secret && (typeof variable.value !== 'object' || variable.value === null)

/** Même variable, avec ce texte : son type et ses autres variantes restent. */
export function withText(variable: FileVariable, text: string): FileVariable {
  const value = inner(variable)
  return withValue(variable, isTyped(value) ? { ...value, data: text } : text)
}

/** Dans la variante choisie, s'il y en a. */
function withValue(variable: FileVariable, next: unknown): FileVariable {
  if (!Array.isArray(variable.value)) return { ...variable, value: next as FileVariable['value'] }
  const variants = variantsOf(variable)
  const at = chosenVariant(variable)
  return { ...variable, value: variants.with(at, { ...variants[at], value: next }) as FileVariable['value'] }
}

/** Même variable, lue autrement : son texte reste. */
export function withType(variable: FileVariable, type: string): FileVariable {
  if (variable.secret) {
    const { type: _, ...declared } = variable
    return type ? { ...declared, type } : declared
  }
  const text = type === 'null' ? 'null' : typeOf(variable) === 'null' ? '' : textOf(variable)
  return withValue(variable, type ? { type, data: text } : text)
}

export function chooseVariant(variable: FileVariable, at: number): FileVariable {
  const variants = variantsOf(variable).map(({ selected: _, ...variant }, i) => (i === at ? { ...variant, selected: true } : variant))
  return { ...variable, value: variants as FileVariable['value'] }
}

/** Déclaration seule : la valeur est au coffre. */
export function asSecret(variable: FileVariable): FileVariable {
  const type = typeOf(variable)
  const { value: _, ...declared } = variable
  return { ...declared, secret: true, ...(type && { type }) }
}

/** Valeur écrite dans le fichier, sous le type que le secret déclarait. */
export function asPlain(variable: FileVariable, text: string): FileVariable {
  const { secret: _, type, ...declared } = variable
  return { ...declared, value: typeof type === 'string' && type ? { type, data: text } : text }
}

/** Dans le coffre, une valeur est littérale : ses `{{…}}` ne seraient plus remplacés. */
export const citesOthers = (variable: FileVariable) => placeholders(textOf(variable)).length > 0

/** Champs, sous `pointer`, dont le fichier porte la valeur en clair. */
export function clearAt(value: unknown, pointer: string): Array<string> {
  if (typeof value === 'string') return maskOf(value) ? [pointer] : []
  return value && typeof value === 'object' ? Object.entries(value).flatMap(([key, inner]) => clearAt(inner, `${pointer}/${key}`)) : []
}

/** Repère d'une valeur sensible écrite en clair dans le fichier : `{{$masked:/http/auth/password}}`. */
export const maskOf = (value: unknown): string | null => String(value ?? '').match(/^\{\{(\$masked:[^{}]*)\}\}$/)?.[1] ?? null
