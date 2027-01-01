// Champs sensibles et défauts de lecture, pour le faux cœur : ce que `core::sensitive` et `core::model` diraient des seules
// situations que montrent les écrans.

import { hasPlainText } from '../../template'
import { certificatesPlace } from '../../network'
import { placeOf, readAt, TAGS } from '../../places'
import { maskOf } from '../../variables'
import type { DocKind, Failure } from '../types'
import { failure } from './text'

type Fields = Record<string, unknown>
const rowsAt = (value: unknown, pointer: string) => {
  const rows = pointer && readAt(value, pointer)
  return Array.isArray(rows) ? (rows as Array<Fields | null>) : []
}
const isSensitiveHeader = (name: unknown) => /^(?:proxy-)?authorization$|^cookie$/i.test(String(name).trim())
const SECRET_FIELDS: Record<string, Array<string>> = { basic: ['password'], digest: ['password'], ntlm: ['password'], bearer: ['token'], apikey: ['value'], oauth2: ['credentials/clientSecret', 'resourceOwner/password'] }

/** Champs sensibles présents : leur objet, leur nom, leur pointeur. */
function sensitive(kind: DocKind, value: Fields): Array<{ owner: Fields; name: string; pointer: string }> {
  const [headers, variables, auth] = (['headers', 'variables', 'auth'] as const).map((part) => placeOf(kind, part))
  const found = (rows: Array<Fields | null>, pointer: string, isSecret: (row: Fields) => boolean) =>
    rows.flatMap((row, i) => (row && isSecret(row) && row.value !== undefined ? [{ owner: row, name: 'value', pointer: `${pointer}/${i}/value` }] : []))
  const own = auth ? readAt(value, auth) : null
  const names = own && typeof own === 'object' ? (SECRET_FIELDS[String((own as Fields).type)] ?? []) : []
  const PROXY = '/config/proxy/config/auth'
  const proxy = readAt(value, PROXY) as Fields | undefined
  const certificates = certificatesPlace(kind)
  return [
    ...rowsAt(value, certificates).flatMap((row, i) => (row?.passphrase === undefined ? [] : [{ owner: row, name: 'passphrase', pointer: `${certificates}/${i}/passphrase` }])),
    ...(proxy?.password === undefined ? [] : [{ owner: proxy, name: 'password', pointer: `${PROXY}/password` }]),
    ...found(rowsAt(value, headers!), headers!, (row) => isSensitiveHeader(row.name)),
    ...found(rowsAt(value, variables!), variables!, (row) => Boolean(row.secret)),
    ...names.flatMap((path) => {
      const [name, holder] = path.split('/').reverse() as [string, string?]
      const owner = (holder ? readAt(own, `/${holder}`) : own) as Fields | undefined
      return owner?.[name] === undefined ? [] : [{ owner, name, pointer: `${auth}/${path}` }]
    }),
  ]
}
export const isSensitive = (kind: DocKind, value: Fields, field: string) => sensitive(kind, value).some(({ pointer }) => pointer === field)
const clearIn = (kind: DocKind, value: Fields) => sensitive(kind, value).filter(({ owner, name }) => hasPlainText(String(owner[name] ?? '')))

/** Copie où chaque champ sensible trouvé par `pick` prend la valeur qu'il rend. */
function changed(kind: DocKind, value: Fields, pick: (written: unknown, pointer: string) => unknown): Fields {
  const next = sensitive(kind, value).map(({ owner, name, pointer }) => [owner[name], pick(owner[name], pointer)])
  if (next.every(([before, after]) => before === after)) return value
  const copy = structuredClone(value)
  for (const [i, field] of sensitive(kind, copy).entries()) field.owner[field.name] = next[i]![1]
  return copy
}
export const mask = (kind: DocKind, value: Fields) => changed(kind, value, (written, pointer) => (hasPlainText(String(written ?? '')) ? `{{$masked:${pointer}}}` : written))
export const unmask = (kind: DocKind, value: Fields, original: Fields) =>
  changed(kind, value, (written) => {
    const pointer = maskOf(written)?.replace('$masked:', '')
    return pointer ? readAt(original, pointer) : written
  })

/** Premier champ sensible en clair que le fichier n'avait pas déjà. */
export function typedInClear(kind: DocKind, value: Fields, file: Fields | null): string | null {
  const known = file ? clearIn(kind, file).map(({ owner, name }) => owner[name]) : []
  return clearIn(kind, value).find(({ owner, name }) => !known.includes(owner[name]))?.pointer ?? null
}

export function issuesOf(kind: DocKind, value: Fields): Array<Failure> {
  const at = (code: string, path: string, params = {}) => failure(code, { path, ...params }, path)
  const lists = [...(['params', 'headers', 'variables'] as const).map((part) => placeOf(kind, part)), '/http/body/data']
  const lines = lists.flatMap((list) => rowsAt(value, list).map((row, i): [Fields, string] => [row ?? {}, `${list}/${i}`]))
  const timeout = readAt(value, `${placeOf(kind, 'settings')}/timeout`)
  const [seq, tags] = [readAt(value, '/info/seq'), readAt(value, TAGS)]
  return [
    ...lines.flatMap(([row, path]) => (row.disabled !== undefined && typeof row.disabled !== 'boolean' ? [at('model.boolean', `${path}/disabled`)] : [])),
    ...clearIn(kind, value).filter(({ owner }) => owner.secret).map(({ pointer }) => at('model.secret_value', pointer)),
    ...(typeof timeout === 'string' && timeout !== 'inherit' ? [at('model.integer', `${placeOf(kind, 'settings')}/timeout`, { max: '4294967295' })] : []),
    ...(tags !== undefined && !Array.isArray(tags) ? [at('model.list', TAGS)] : []),
    ...(seq !== undefined && typeof seq !== 'number' ? [at('model.integer', '/info/seq', { max: '4294967295' })] : []),
  ]
}
