// Où chaque sorte de document range ce que les mêmes volets modifient : sous `http` dans une requête, sous `request` dans
// un dossier ou la collection, à la racine d'un environnement.

import type { DocKind, Failure } from './api'

export type Part = 'params' | 'body' | 'headers' | 'auth' | 'variables' | 'scripts' | 'tests' | 'settings'

const PARENT = { headers: '/request/headers', auth: '/request/auth', variables: '/request/variables', scripts: '/request/scripts', settings: '/request/settings/http' }
const PLACES: Record<DocKind, Partial<Record<Part, string>>> = {
  request: { params: '/http/params', body: '/http/body', headers: '/http/headers', auth: '/http/auth', variables: '/runtime/variables', scripts: '/runtime/scripts', tests: '/runtime/assertions', settings: '/settings' },
  folder: PARENT,
  collection: PARENT,
  environment: { variables: '/variables' },
}

/** Volets de chaque document, dans l'ordre. */
export const PARTS: Record<DocKind, Array<Part>> = {
  request: ['params', 'body', 'headers', 'auth', 'variables', 'scripts', 'tests', 'settings'],
  folder: ['headers', 'auth', 'variables', 'scripts', 'settings'],
  collection: ['headers', 'auth', 'variables', 'scripts', 'settings'],
  environment: ['variables'],
}

/** Champs montrés hors des volets. */
const APART: Record<DocKind, Array<string>> = { request: ['/http/method', '/http/url'], folder: [], collection: [], environment: ['/extends', '/color'] }

/** Pointeur de ce volet dans le document. Vide : cette sorte de document n'en a pas. */
export const placeOf = (kind: DocKind, part: Part) => PLACES[kind][part] ?? ''

/** Certificats client que ce fichier déclare lui-même. Aucun écran ne les modifie : on dit combien, et où. */
export function declaredCertificates(kind: DocKind, file: unknown): number {
  if (kind !== 'collection' && kind !== 'environment') return 0
  const written = readAt(file, kind === 'environment' ? '/clientCertificates' : '/config/clientCertificates')
  return Array.isArray(written) ? written.length : 0
}

/** Refus de l'aperçu qu'un volet écrit déjà à son champ : fichier joint, authentification. Les autres ne se lisent que près de l'adresse. */
const TOLD: Array<[code: string, Part]> = [['request.file_', 'body'], ['request.auth_unsupported', 'auth']]
/** Volet où ce refus se lit en entier. `null` : aucun, ou un défaut hérité, dont le champ est ailleurs. */
export const toldIn = ({ code, field }: Failure): Part | null => (field === null ? null : (TOLD.find(([start]) => code.startsWith(start))?.[1] ?? null))

type Fields = Record<string, unknown>
export const isObject = (value: unknown): value is Fields => typeof value === 'object' && value !== null && !Array.isArray(value)
const keysOf = (pointer: string) => pointer.split('/').slice(1)

export const readAt = (file: unknown, pointer: string): unknown =>
  keysOf(pointer).reduce((found: unknown, key) => (typeof found === 'object' && found !== null ? (found as Fields)[key] : undefined), file)

/** Copie où ce champ vaut `value` ; `undefined` le retire. Les autres champs, inconnus compris, restent. */
export function writeAt<File extends object>(file: File, pointer: string, value: unknown): File {
  const [key = '', ...rest] = keysOf(pointer)
  const inside = (file as Fields)[key]
  const next = rest.length ? writeAt(isObject(inside) ? inside : {}, `/${rest.join('/')}`, value) : value
  const { [key]: _, ...others } = file as Fields
  return (next === undefined ? others : { ...file, [key]: next }) as File
}

/** Même chose pour une liste. Vide, elle s'enlève, et l'objet qui ne contenait qu'elle aussi : ajouter puis retirer ne change rien. */
export function writeList<File extends object>(file: File, pointer: string, list: Array<unknown>): File {
  const next = writeAt(file, pointer, list.length ? list : undefined)
  const parent = pointer.slice(0, pointer.lastIndexOf('/'))
  const rest = parent ? readAt(next, parent) : null
  return isObject(rest) && !Object.keys(rest).length ? writeAt(next, parent, undefined) : next
}

/** Champ d'authentification à l'écran. `name` : son chemin dans l'authentification, `credentials/clientId`. */
export const authFieldId = (name: string) => `auth-${name.replaceAll('/', '-')}`

// ---- Problèmes signalés par le cœur

/** Ceux de ce champ, et de ce qu'il contient. */
export const issuesAt = (issues: Array<Failure>, pointer: string) => issues.filter(({ field }) => field !== null && (field === pointer || field.startsWith(`${pointer}/`)))

/** Fichier joint que l'aperçu refuse, s'il est à cet endroit. `null` : celui dont le cœur n'a pas su dire la ligne. */
export function fileFailure(failure: Failure | null, pointer: string | null): Failure | null {
  if (!failure?.code.startsWith('request.file_')) return null
  return (pointer === null ? failure.field === null : issuesAt([failure], pointer).length > 0) ? failure : null
}

/** Ceux qu'aucun champ à l'écran ne porte. */
export function issuesElsewhere(kind: DocKind, issues: Array<Failure>): Array<Failure> {
  const shown = [...APART[kind], ...PARTS[kind].map((part) => placeOf(kind, part))]
  const isShown = (issue: Failure) => shown.some((pointer) => issuesAt([issue], pointer).length > 0)
  return issues.filter((issue) => !isShown(issue))
}
