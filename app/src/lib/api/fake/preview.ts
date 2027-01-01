// Requête résolue, pour le faux cœur : ce que `core::request` rendrait des situations que montrent les écrans.

import { authKind } from '../../shape'
import type { Auth, Entry, OAuth2, ParentFile, RequestFile, RequestSettings } from '../index'
import type { Failure, Header, InheritedSettings, Origin, Preview, ProxyUse, Settings } from '../types'
import { jsonFault } from './json'
import { type Sized, sized } from './joined'
import { MASK } from '../../template'
import type { Scopes } from './render'
import { failure } from './text'

export type Chain = {
  request: RequestFile
  /** Du plus proche au plus lointain, collection comprise. */
  parents: Array<{ origin: Origin; file: ParentFile }>
}
/** Ce que les fichiers de la collection ne disent pas. */
export type Facts = { sizeOf: (path: string, field: string) => number; isAllowed: (proxy: string) => boolean; isByScript: boolean }

const REQUEST: Origin = { level: 'request', name: '', path: null }

export function effectiveAuth({ request, parents }: Chain): { auth: Exclude<Auth, string>; origin: Origin } | null {
  const levels = [{ auth: request.http?.auth, origin: REQUEST }, ...parents.map(({ file, origin }) => ({ auth: file.request?.auth, origin }))]
  const first = levels.find((level) => level.auth !== 'inherit')
  return typeof first?.auth === 'object' && first.auth ? { auth: first.auth, origin: first.origin } : null
}

/** Défaut d'un XML, tel que le navigateur le dit. */
function xmlFault(text: string): Failure | null {
  const told = new DOMParser().parseFromString(text, 'text/xml').querySelector('parsererror')?.textContent
  if (!told) return null
  const [, line = '1', column = '1'] = told.match(/line (\d+) at column (\d+)/) ?? []
  return failure('convert.syntax', { line, column, expected: 'tag' })
}

type Credential = { header: [string, string] | null; query: [string, string] | null }

function credential(auth: Exclude<Auth, string>, origin: Origin, scopes: Scopes, mask?: string): Credential {
  const text = (value: unknown, own = mask) => scopes.render(String(value ?? ''), own)
  if (auth.type === 'bearer') return { header: ['Authorization', `Bearer ${text(auth.token)}`], query: null }
  if (auth.type === 'basic') {
    const pair = `${text(auth.username, undefined)}:${text(auth.password, undefined)}`
    return { header: ['Authorization', `Basic ${mask ?? btoa(pair)}`], query: null }
  }
  if (auth.type === 'apikey') {
    const pair: [string, string] = [text(auth.key), text(auth.value)]
    return auth.placement === 'query' ? { header: null, query: pair } : { header: pair, query: null }
  }
  if (auth.type === 'digest' || auth.type === 'ntlm') {
    // La réponse au défi se calcule à l'envoi.
    text(JSON.stringify(auth))
    const scheme = { digest: 'Digest', ntlm: 'NTLM', negotiate: 'Negotiate' }[authKind(auth)]
    return { header: ['Authorization', `${scheme} ${MASK}`], query: null }
  }
  const { flow, tokenConfig, ...config } = auth as OAuth2
  if (auth.type === 'oauth2' && flow) {
    // Les siennes manquent peut-être ; le jeton, lui, se demande à l'envoi.
    text(JSON.stringify(config))
    const { header, query } = tokenConfig?.placement ?? {}
    return { header: header === undefined && query !== undefined ? null : ['Authorization', `${text(header ?? 'Bearer')} ${MASK}`.trim()], query: null }
  }
  const kind = String((auth as { type?: unknown }).type)
  // Le cœur les signe à l'envoi : l'aperçu n'en montre que l'en-tête, masqué.
  if (['wsse', 'awsv4', 'oauth1', 'akamai-edgegrid'].includes(kind)) return { header: [kind === 'wsse' ? 'X-WSSE' : 'Authorization', MASK], query: null }
  if (origin.path === null) throw failure('request.auth_unsupported', { kind }, '/http/auth')
  throw failure('request.auth_unsupported_inherited', { kind, path: origin.path ? `${origin.path}/folder.yml` : 'opencollection.yml' })
}

export function bodyText(file: RequestFile): string {
  const body = Array.isArray(file.http?.body) ? undefined : file.http?.body
  return body && (body.type === 'json' || body.type === 'xml' || body.type === 'text') ? String(body.data ?? '') : ''
}

const THIS_MACHINE = /^http:\/\/(?:localhost|[\w.-]+\.localhost|127\.[\d.]+|\[::1\])(?=[:/?#]|$)/i
export const isThisMachine = (address: string) => THIS_MACHINE.test(address)

/** Tel qu'il sera joint : minuscules et punycode, où une lettre qui en imite une autre se voit. Illisible : refusé avant toute question. */
function joinedHost(written: string): string {
  if (!written || written.includes('{{')) return written
  try {
    return new URL(`http://${written}`).hostname
  } catch {
    throw failure('request.proxy_host')
  }
}

/** Proxy écrit par la collection. `null` : aucun, ou celui du poste, que le faux cœur ne lit pas. */
export function collectionProxy({ parents }: Chain, scopes: Scopes, facts: Facts, mask?: string): ProxyUse | null {
  const root = parents.at(-1)?.file as ParentFile | undefined
  const { inherit, disabled, config } = root?.config?.proxy ?? {}
  if (inherit !== false || disabled) return null
  if (!String(config?.hostname ?? '').trim()) throw failure('request.proxy_host')
  scopes.place = null
  const at = (hidden?: string) => {
    const host = scopes.render(String(config?.hostname ?? ''), hidden)
    return `${hidden && host.includes(hidden) ? host : joinedHost(host)}:${scopes.render(String(config?.port ?? 80), hidden)}`
  }
  return { address: at(mask), fromCollection: true, allowed: facts.isAllowed(at()) }
}

/** Hôte et port d'une adresse. `null` : elle n'est pas complète. */
export const serverOf = (address: string) => /^(?:https?:\/\/)?([^/?#{}]+)/i.exec(address)?.[1]!.toLowerCase() ?? null

const settingsOf = (file: ParentFile) => file.request?.settings?.http ?? {}

export function inheritedSettings(parents: Chain['parents'], settings: Settings): InheritedSettings {
  function nearest<Value>(name: keyof RequestSettings, usual: Value) {
    const found = parents.find(({ file }) => !['undefined', 'string'].includes(typeof settingsOf(file)[name]))
    return found ? { value: settingsOf(found.file)[name] as Value, origin: found.origin } : { value: usual, origin: null }
  }
  return {
    timeout: nearest('timeout', settings.timeoutMs),
    followRedirects: nearest('followRedirects', settings.followRedirects),
    maxRedirects: nearest('maxRedirects', settings.maxRedirects),
    encodeUrl: nearest('encodeUrl', true),
    forwardAuthorizationHeader: nearest('forwardAuthorizationHeader', false),
    omitHeaders: parents.flatMap(({ file, origin }) => (settingsOf(file).omitHeaders ?? []).map((name) => ({ name: String(name), origin }))),
  }
}

type Lines = { own: Array<Header>; token: Credential['header']; address: string; body: Sized }
/** En-têtes que personne n'a écrits, sauf ceux que les réglages retirent. */
function automatic({ request, parents }: Chain, { own, token, address, body }: Lines): Array<[string, string]> {
  const omitted = [request.settings ?? {}, ...parents.map(({ file }) => settingsOf(file))].flatMap((settings) => settings.omitHeaders ?? []).map((name) => String(name).trim().toLowerCase())
  const isFree = (name: string) => ![...omitted, ...own.map((entry) => entry.name.toLowerCase())].includes(name.toLowerCase())
  const added: Array<[string, string]> = [
    ['User-Agent', 'IamApi/0.1'],
    ['Accept', 'application/json, text/plain, */*'],
    ['Accept-Encoding', 'gzip, deflate, br, zstd'],
    ...(body.contentType ? [['Content-Type', body.contentType] as [string, string]] : []),
    ...(body.size ? [['Content-Length', String(body.size)] as [string, string]] : []),
  ]
  const isChunked = body.size > 0 && omitted.includes('content-length')
  return [
    ...(token ? [token] : []),
    ['Host', address.replace(/^\w+:\/\//, '').split(/[/?]/)[0] ?? ''],
    ...added.filter(([name]) => isFree(name)),
    ...(isChunked ? [['Transfer-Encoding', 'chunked'] as [string, string]] : []),
  ]
}

export function preview(chain: Chain, scopes: Scopes, facts: Facts, mask: string | undefined = MASK): Omit<Preview, 'writes' | 'verifyTls'> {
  scopes.missing.clear()
  const http = chain.request.http ?? {}
  const text = (value: unknown) => scopes.render(String(value ?? ''), mask)
  const active = (list: unknown, origin: Origin) =>
    (Array.isArray(list) ? (list as Array<Entry | null>) : []).flatMap((entry): Array<Header> => {
      if (!entry?.name || entry.disabled === true) return []
      const value = text(entry.value)
      return [{ name: text(entry.name), value, masked: value.includes(MASK), origin }]
    })
  scopes.place = 'address'
  const written = text(http.url)
  scopes.place = 'auth'
  const auth = effectiveAuth(chain)
  const { header: token, query } = auth ? credential(auth.auth, auth.origin, scopes, mask) : { header: null, query: null }
  scopes.place = 'headers'
  const own = active(http.headers, REQUEST)
  // Le niveau le plus proche l'emporte sur les autres.
  for (const { file, origin } of chain.parents)
    for (const inherited of active(file.request?.headers, origin)) if (!own.some((other) => other.name.toLowerCase() === inherited.name.toLowerCase())) own.push(inherited)
  const complete = /^[a-z][a-z0-9+.-]*:\/\//i.test(written) || !written || written.startsWith('{{') ? written : `http://${written}`
  const address = query ? `${complete}${complete.includes('?') ? '&' : '?'}${query[0]}=${query[1]}` : complete
  scopes.place = 'body'
  const body = sized(chain.request, { render: (part) => scopes.render(part), sizeOf: facts.sizeOf })
  const real = scopes.render(bodyText(chain.request))
  const syntax = Array.isArray(http.body) || real.trim() === '' ? null : http.body?.type
  const layers = [chain.request.runtime, ...chain.parents.map(parent => parent.file.request)]
  const ignored: Preview['ignored'] = []
  for (const kind of ['scripts', 'actions', 'assertions'] as const) {
    if (layers.some(layer => {
      const rows = layer?.[kind]
      return Array.isArray(rows) && rows.some(row => row && !row.disabled && (kind !== 'scripts' || row.code?.trim?.()))
    })) ignored.push(kind)
  }
  const proxy = collectionProxy(chain, scopes, facts, mask)
  return {
    // Comme le cœur l'envoie, quelle que soit la casse du fichier.
    method: String(http.method || 'GET').toUpperCase(),
    address,
    headers: [...own, ...automatic(chain, { own, token, address, body }).map(([name, value]): Header => ({ name, value, masked: value.includes(MASK), origin: null }))],
    bodySize: body.size,
    // Sur le texte écrit : une position après remplacement ne désignerait rien à l'écran.
    bodyFailure: syntax === 'json' ? (jsonFault(bodyText(chain.request)) ?? jsonFault(real)) : syntax === 'xml' ? xmlFault(bodyText(chain.request)) : null,
    auth: auth && { kind: authKind(auth.auth), origin: auth.origin },
    proxy: isThisMachine(address) ? null : proxy,
    proxyByScript: facts.isByScript && !proxy && !isThisMachine(address),
    missing: [...scopes.missing.values()],
    ignored,
  }
}
