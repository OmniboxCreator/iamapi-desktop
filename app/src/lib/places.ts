// Où chaque sorte de document range ce que les mêmes volets modifient : sous `http` dans une requête, sous `request` dans
// un dossier ou la collection, à la racine d'un environnement.

import type { DocKind, Failure } from './api'

/** `run` : exécuter ce dossier ou cette collection. Rien ne s'en écrit dans le fichier. */
export type Part = 'params' | 'body' | 'headers' | 'auth' | 'variables' | 'scripts' | 'tests' | 'settings' | 'run'
/** `extract` : valeurs de la réponse à garder, dans le volet des scripts. */
type Place = Part | 'extract'

const PARENT = { headers: '/request/headers', auth: '/request/auth', variables: '/request/variables', scripts: '/request/scripts', extract: '/request/actions', settings: '/request/settings/http' }
const PLACES: Record<DocKind, Partial<Record<Place, string>>> = {
  request: { params: '/http/params', body: '/http/body', headers: '/http/headers', auth: '/http/auth', variables: '/runtime/variables', scripts: '/runtime/scripts', extract: '/runtime/actions', tests: '/runtime/assertions', settings: '/settings' },
  folder: PARENT,
  collection: PARENT,
  environment: { variables: '/variables' },
}

/** Volets de chaque document, dans l'ordre. */
export const PARTS: Record<DocKind, Array<Part>> = {
  request: ['params', 'body', 'headers', 'auth', 'variables', 'scripts', 'tests', 'settings'],
  folder: ['headers', 'auth', 'variables', 'scripts', 'settings', 'run'],
  collection: ['headers', 'auth', 'variables', 'scripts', 'settings', 'run'],
  environment: ['variables'],
}

/** Étiquettes d'une requête ou d'un dossier, dans leurs Réglages : à côté de ceux de l'envoi, pas parmi eux. */
export const TAGS = '/info/tags'
export const hasTags = (kind: DocKind) => kind === 'request' || kind === 'folder'

/** Champs montrés hors des volets. */
const APART: Record<DocKind, Array<string>> = { request: ['/http/method', '/http/url', TAGS], folder: [TAGS], collection: [], environment: ['/extends', '/color'] }

/** Pointeur de ce volet dans le document. Vide : cette sorte de document n'en a pas. */
export const placeOf = (kind: DocKind, part: Place) => PLACES[kind][part] ?? ''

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

/** Même chose pour une liste. Vide, elle s'enlève. */
export const writeList = <File extends object>(file: File, pointer: string, list: ReadonlyArray<unknown>): File => writeOrDrop(file, pointer, list.length ? list : undefined)

/** Retiré, les objets qui ne contenaient que ce champ partent avec lui : ajouter puis retirer ne change rien. */
export function writeOrDrop<File extends object>(file: File, pointer: string, value: unknown): File {
  const next = writeAt(file, pointer, value)
  const parent = pointer.slice(0, pointer.lastIndexOf('/'))
  const rest = parent ? readAt(next, parent) : null
  return isObject(rest) && !Object.keys(rest).length ? writeOrDrop(next, parent, undefined) : next
}

/** Champ d'authentification à l'écran. `name` : son chemin dans l'authentification, `credentials/clientId`. */
export const authFieldId = (name: string) => `auth-${name.replaceAll('/', '-')}`

// ---- Problèmes signalés par le cœur

/** Ceux de ce champ, et de ce qu'il contient. Aucun pour un volet qui n'a pas de place dans le fichier. */
export const issuesAt = (issues: Array<Failure>, pointer: string) => (pointer ? issues.filter(({ field }) => field !== null && (field === pointer || field.startsWith(`${pointer}/`))) : [])

/** Fichier joint que l'aperçu refuse, s'il est à cet endroit. `null` : celui dont le cœur n'a pas su dire la ligne. */
export function fileFailure(failure: Failure | null, pointer: string | null): Failure | null {
  if (!failure?.code.startsWith('request.file_')) return null
  return (pointer === null ? failure.field === null : issuesAt([failure], pointer).length > 0) ? failure : null
}

/** Ceux qu'aucun champ à l'écran ne porte. */
export function issuesElsewhere(kind: DocKind, issues: Array<Failure>): Array<Failure> {
  const shown = [...APART[kind], ...([...PARTS[kind], 'extract'] as const).map((part) => placeOf(kind, part))]
  const isShown = (issue: Failure) => shown.some((pointer) => issuesAt([issue], pointer).length > 0)
  return issues.filter((issue) => !isShown(issue))
}
