// Forme d'un fichier. Rust garde une valeur mal typée et la signale dans `issues` : le formulaire, lui, ne saurait ni la
// montrer ni la réécrire sans la perdre. Le fichier s'ouvre alors en texte.

import type { Auth, DocKind } from './api'
import { isObject, readAt } from './places'

type Check = (value: unknown) => boolean

const isText: Check = (value) => value === null || ['string', 'number', 'boolean'].includes(typeof value)
const isTyped: Check = (value) => isObject(value) && typeof (value as { type?: unknown }).type === 'string'
const isList =
  (check: Check): Check =>
  (value) =>
    Array.isArray(value) && value.every(check)
const isPair: Check = (value) => isObject(value) && isText((value as { name?: unknown }).name ?? null)
/** Une valeur en liste est faite de variantes : des objets, dont l'écran lit le titre et la valeur. */
const isVariable: Check = (value) => isPair(value) && (!Array.isArray((value as { value?: unknown }).value) || isList(isObject)((value as { value?: unknown }).value))

/** Objet dont ces champs, s'ils sont là, ont cette forme. */
const has =
  (fields: Record<string, Check>): Check =>
  (value) =>
    isObject(value) && Object.entries(fields).every(([name, check]) => (value[name] ?? null) === null || check(value[name]))

const isField = has({ name: isText, value: (value) => isText(value) || isList(isText)(value), contentType: isText })
/** Forme de `data`. Un corps d'un type inconnu ne se montre pas en formulaire : rien à contrôler. */
const DATA: Record<string, Check> = {
  json: isText,
  xml: isText,
  text: isText,
  'form-urlencoded': isList(isPair),
  'multipart-form': isList(isField),
  file: isList(has({ filePath: isText, contentType: isText })),
}
const isBody: Check = (value) => isTyped(value) && has({ data: DATA[(value as { type: string }).type] ?? (() => true) })(value)
const isVariant: Check = (value) => isObject(value) && ((value as { body?: unknown }).body === undefined || isBody((value as { body?: unknown }).body))

const isScripts = isList(has({ type: isText, code: value => typeof value === 'string', disabled: value => typeof value === 'boolean' }))
const isLines = isList((row) => isPair(row) && isText((row as { value?: unknown }).value ?? null))
const isOAuth2 = has({ credentials: isObject, resourceOwner: isObject, pkce: isObject, tokenConfig: has({ placement: isObject }) })
const isAuth: Check = (value) => typeof value === 'string' || (isTyped(value) && ((value as { type: string }).type !== 'oauth2' || isOAuth2(value)))

/** Type montré : Negotiate s'écrit `ntlm` avec le domaine `negotiate:`, que Bruno garde tel quel. */
export function authKind(auth: Auth): string {
  if (typeof auth === 'string') return auth
  const isNegotiate = auth.type === 'ntlm' && String(auth.domain ?? '').trim().toLowerCase() === 'negotiate:'
  return isNegotiate ? 'negotiate' : auth.type
}

const PARENT: Array<[pointer: string, Check]> = [
  ['/request', isObject],
  ['/request/headers', isLines],
  ['/request/auth', isAuth],
  ['/request/variables', isList(isVariable)],
  ['/request/scripts', isScripts],
  ['/request/settings', isObject],
  ['/request/settings/http', isObject],
  ['/request/settings/http/omitHeaders', isList(isText)],
]
const SHAPES: Record<DocKind, Array<[pointer: string, Check]>> = {
  request: [
    ['/http', isObject],
    ['/http/method', isText],
    ['/http/url', isText],
    ['/http/headers', isLines],
    ['/http/params', isLines],
    ['/http/body', (value) => isBody(value) || isList(isVariant)(value)],
    ['/http/auth', isAuth],
    ['/runtime', isObject],
    ['/runtime/variables', isList(isVariable)],
    ['/runtime/scripts', isScripts],
    ['/runtime/assertions', isList(has({ expression: isText, operator: isText, value: isText, disabled: value => typeof value === 'boolean' }))],
    ['/settings', isObject],
    ['/settings/omitHeaders', isList(isText)],
  ],
  folder: PARENT,
  collection: PARENT,
  environment: [
    ['/color', isText],
    ['/extends', (value) => isText(value) || isList(isText)(value)],
    ['/variables', isList(isVariable)],
  ],
}

/** Premier champ que le formulaire ne sait pas montrer, en pointeur JSON. Un champ absent ou vide convient. */
export function misshapen(file: unknown, kind: DocKind = 'request'): string | null {
  return SHAPES[kind].find(([pointer, check]) => (readAt(file, pointer) ?? null) !== null && !check(readAt(file, pointer)))?.[0] ?? null
}
