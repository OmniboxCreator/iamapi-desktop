// Ce que la complétion propose, et ce qu'elle remplace. Fonctions pures : la liste et les touches sont dans `state/completer`.

import type { Variable } from './api'
import { plain } from './tree'

export type Reference = { from: number; to: number; typed: string }

const count = (text: string, wanted: string) => text.split(wanted).length - 1

/**
 * `{{…` ouvert avant le curseur, encore sans `}}`. `to` va jusqu'aux accolades qui le ferment déjà ; celles d'un objet JSON
 * écrit sur la même ligne n'en sont pas.
 */
export function openReference(text: string, caret: number): Reference | null {
  const typed = text.slice(0, caret).match(/\{\{([^{}]*)$/)?.[1]
  if (typed === undefined) return null
  const from = caret - typed.length - 2
  const [closing, braces = ''] = text.slice(caret).match(/^[^{}\n"',&?/]*(\}{2,})/) ?? []
  const before = text.slice(0, from)
  const pending = Math.max(0, count(before, '{') - count(before, '}'))
  const isClosed = closing !== undefined && braces.length - pending >= 2
  return { from, to: isClosed ? caret + closing.length - braces.length + 2 : caret, typed }
}

type Entry = { variable: Variable; key: string }
/** Une fois par table : normaliser 1 000 noms à chaque frappe se sentirait. */
const prepared = new WeakMap<ReadonlyMap<string, Variable>, Array<Entry>>()
function entriesOf(variables: ReadonlyMap<string, Variable>): Array<Entry> {
  let entries = prepared.get(variables)
  if (!entries) prepared.set(variables, (entries = [...variables.values()].map((variable) => ({ variable, key: plain(variable.name) }))))
  return entries
}

/** Variables dont le nom contient ce qui est tapé, celles qui commencent ainsi d'abord. */
export function matching(variables: ReadonlyMap<string, Variable>, typed: string): Array<Variable> {
  const wanted = plain(typed.trim())
  const found = entriesOf(variables).filter(({ key }) => key.includes(wanted))
  return [...found.filter(({ key }) => key.startsWith(wanted)), ...found.filter(({ key }) => !key.startsWith(wanted))].map(({ variable }) => variable)
}

// ---- En-têtes courants d'une requête (registre IANA, et usages)

const NAMES = [
  'Accept', 'Accept-Charset', 'Accept-Encoding', 'Accept-Language', 'Authorization', 'Cache-Control', 'Connection', 'Content-Disposition', 'Content-Encoding',
  'Content-Language', 'Content-Type', 'Cookie', 'Date', 'Expect', 'Forwarded', 'From', 'Idempotency-Key', 'If-Match', 'If-Modified-Since', 'If-None-Match',
  'If-Range', 'If-Unmodified-Since', 'Origin', 'Pragma', 'Prefer', 'Proxy-Authorization', 'Range', 'Referer', 'TE', 'Traceparent', 'Tracestate', 'User-Agent', 'Via',
  'X-Api-Key', 'X-Correlation-Id', 'X-Csrf-Token', 'X-Forwarded-For', 'X-Forwarded-Host', 'X-Forwarded-Proto', 'X-Http-Method-Override', 'X-Request-Id', 'X-Requested-With',
]
const TYPES = [
  'application/json', 'application/xml', 'application/x-www-form-urlencoded', 'application/octet-stream', 'application/pdf', 'application/zip', 'application/javascript',
  'application/graphql', 'application/hal+json', 'application/ld+json', 'application/problem+json', 'application/vnd.api+json', 'application/x-ndjson', 'application/yaml',
  'audio/mpeg', 'image/gif', 'image/jpeg', 'image/png', 'image/svg+xml', 'image/webp', 'text/csv', 'text/css', 'text/event-stream', 'text/html', 'text/markdown', 'text/plain', 'text/xml', 'video/mp4',
]
const VALUES = new Map(Object.entries({
  accept: ['*/*', ...TYPES],
  'accept-charset': ['utf-8', 'iso-8859-1'],
  'accept-encoding': ['gzip', 'deflate', 'br', 'zstd', 'identity', 'gzip, deflate, br, zstd'],
  'accept-language': ['fr-FR', 'fr-FR, fr;q=0.9, en;q=0.8', 'en-US', 'en-GB', 'de-DE', 'es-ES', 'it-IT', '*'],
  'cache-control': ['no-cache', 'no-store', 'max-age=0', 'max-stale', 'only-if-cached', 'no-transform'],
  connection: ['keep-alive', 'close'],
  'content-disposition': ['inline', 'attachment', 'attachment; filename="fichier.txt"'],
  'content-encoding': ['gzip', 'deflate', 'br', 'zstd', 'identity'],
  'content-type': TYPES,
  expect: ['100-continue'],
  'if-match': ['*'],
  'if-none-match': ['*'],
  pragma: ['no-cache'],
  prefer: ['return=minimal', 'return=representation', 'respond-async'],
  range: ['bytes=0-1023'],
  te: ['trailers', 'gzip', 'deflate'],
  'x-forwarded-proto': ['https', 'http'],
  'x-http-method-override': ['PUT', 'PATCH', 'DELETE'],
  'x-requested-with': ['XMLHttpRequest'],
}))

/** Textes courants pour ce champ : `header-name`, `header-value:<nom>`, `content-type`. Vide si rien n'est à compléter. */
export function suggestions(kind: string, typed: string): Array<string> {
  const list = kind === 'header-name' ? NAMES : kind === 'content-type' ? TYPES : kind.startsWith('header-value:') ? (VALUES.get(kind.slice('header-value:'.length).trim().toLowerCase()) ?? []) : []
  const wanted = typed.trim().toLowerCase()
  const found = list.filter((text) => text.toLowerCase().includes(wanted) && text.toLowerCase() !== wanted)
  return [...found.filter((text) => text.toLowerCase().startsWith(wanted)), ...found.filter((text) => !text.toLowerCase().startsWith(wanted))]
}
