// Changement du type de corps : l'en-tête Content-Type suit, et ce qui a été écrit se retrouve en revenant.

import type { Body, Entry, RequestFile } from './api'

export type TextBody = Extract<Body, { type: 'json' | 'xml' | 'text' }>
export const isTextBody = (body: Body): body is TextBody => ['json', 'xml', 'text'].includes(body.type)

/** Types dont l'en-tête s'écrit ici. Une limite ou l'extension d'un fichier décident des autres, à l'envoi. */
const CONTENT_TYPES: Partial<Record<Body['type'], string>> = {
  json: 'application/json',
  xml: 'application/xml',
  text: 'text/plain',
  'form-urlencoded': 'application/x-www-form-urlencoded',
}

/** Dernier texte, et dernier corps de chaque autre type, tant que l'onglet est ouvert. */
export type Written = { text?: string; others?: Partial<Record<string, Body>> }

export function remember(written: Written, body: Body): Written {
  if (isTextBody(body)) return { ...written, text: String(body.data ?? '') }
  return body.type === 'none' ? written : { ...written, others: { ...written.others, [body.type]: body } }
}

/** Corps de ce type, rempli avec ce qui avait été écrit. Le texte passe d'un type de texte à l'autre ; les champs d'un formulaire, à un formulaire de fichiers. */
export function bodyOf(type: Body['type'], { text = '', others = {} }: Written): Body {
  const own = others[type]
  if (own) return own
  if (type === 'multipart-form') return { type, data: ((others['form-urlencoded']?.data ?? []) as Array<Entry>).map((field) => ({ ...field, type: 'text' })) }
  if (type === 'form-urlencoded' || type === 'file') return { type, data: [] }
  if (type === 'none') return { type }
  return { type, data: type === 'json' && !text ? '{\n  \n}' : text } as Body
}

/** Ajoute, corrige ou retire Content-Type, sans toucher à un type que ce menu n'écrit pas. `; charset=…` reste. */
export function withContentType(headers: Array<Entry>, type: Body['type']): Array<Entry> {
  const wanted = CONTENT_TYPES[type]
  const at = headers.findIndex((header) => String(header.name).toLowerCase() === 'content-type')
  if (at < 0) return wanted ? [{ name: 'Content-Type', value: wanted }, ...headers] : headers
  const [written = '', ...params] = String(headers[at]!.value).split(';')
  if (!Object.values(CONTENT_TYPES).includes(written.trim().toLowerCase())) return headers
  return wanted ? headers.with(at, { ...headers[at]!, value: [wanted, ...params].join(';') }) : headers.toSpliced(at, 1)
}

/** Seule la variante choisie change ; les autres et les champs inconnus restent. */
export function withBody(file: RequestFile, body: Body): RequestFile {
  const old = file.http?.body
  if (!Array.isArray(old) || !old.length) return { ...file, http: { ...file.http, body } }
  const at = chosen(old)
  return { ...file, http: { ...file.http, body: old.with(at, { ...old[at]!, body }) } }
}

/** Pointeur du corps employé. */
export function bodyPlace(file: RequestFile): string {
  const body = file.http?.body
  return Array.isArray(body) && body.length ? `/http/body/${chosen(body)}/body` : '/http/body'
}

const chosen = (variants: Array<{ selected?: boolean }>) => Math.max(0, variants.findIndex((variant) => variant.selected))

export function currentBody(file: RequestFile): Body {
  const body = file.http?.body
  return (Array.isArray(body) ? body[chosen(body)]?.body : body) ?? { type: 'none' }
}
