// Configuration OAuth 2.0 d'un fichier : parcours, champs de chacun, PKCE et place du jeton. Fonctions pures.

import type { AddedParameter, OAuth2 } from './api'
import { isObject, writeList } from './places'

export type Flow = NonNullable<OAuth2['flow']>
export const FLOWS: Array<Flow> = ['client_credentials', 'authorization_code', 'resource_owner_password_credentials', 'implicit']

/** Champs que lit `core::oauth` pour chaque parcours, dans l'ordre de l'écran. */
const FIELDS: Record<Flow, Array<string>> = {
  client_credentials: ['accessTokenUrl', 'credentials/clientId', 'credentials/clientSecret', 'credentials/placement', 'scope'],
  resource_owner_password_credentials: ['accessTokenUrl', 'resourceOwner/username', 'resourceOwner/password', 'credentials/clientId', 'credentials/clientSecret', 'credentials/placement', 'scope'],
  authorization_code: ['authorizationUrl', 'accessTokenUrl', 'callbackUrl', 'credentials/clientId', 'credentials/clientSecret', 'credentials/placement', 'scope', 'state', 'pkce'],
  implicit: ['authorizationUrl', 'callbackUrl', 'credentials/clientId', 'scope', 'state'],
}
export const fieldsOf = (auth: OAuth2): Array<string> => [...(isKnown(auth) ? FIELDS[auth.flow] : []), ...(renews(auth, auth.refreshTokenUrl) ? ['refreshTokenUrl'] : [])]

const isKnown = (auth: OAuth2): auth is OAuth2 & { flow: Flow } => auth.flow !== undefined && Object.hasOwn(FIELDS, auth.flow)
/** Le parcours implicite ne donne pas de jeton de renouvellement. */
export const mayRenew = (auth: OAuth2) => isKnown(auth) && auth.flow !== 'implicit'
/** Ce qui règle un renouvellement se montre s'il sert, ou s'il est déjà écrit. */
const renews = (auth: OAuth2, written: unknown) => mayRenew(auth) && (auth.settings?.autoRefreshToken === true || Boolean(written))

export type Requested = 'authorizationRequest' | 'accessTokenRequest' | 'refreshTokenRequest'
/** Demandes auxquelles ce parcours peut ajouter des paramètres. */
export const listsOf = (auth: OAuth2): Array<Requested> => [
  ...(auth.flow === 'authorization_code' || auth.flow === 'implicit' ? ['authorizationRequest' as const] : []),
  ...(mayRenew(auth) ? ['accessTokenRequest' as const] : []),
  ...(renews(auth, auth.additionalParameters?.refreshTokenRequest?.length) ? ['refreshTokenRequest' as const] : []),
]
export const withList = (auth: OAuth2, list: Requested, rows: Array<AddedParameter>): OAuth2 => writeList(auth, `/additionalParameters/${list}`, rows)

export type Pkce = 'S256' | 'plain' | 'off'
export const pkceOf = ({ pkce }: OAuth2): Pkce => (pkce?.disabled === true ? 'off' : pkce?.method === 'plain' ? 'plain' : 'S256')
export function withPkce(auth: OAuth2, wanted: Pkce): OAuth2 {
  if (wanted === 'off') return { ...auth, pkce: { ...auth.pkce, disabled: true } }
  const { disabled: _, ...pkce } = auth.pkce ?? {}
  return { ...auth, pkce: { ...pkce, method: wanted } }
}

/** Les champs de l'ancien parcours restent dans le fichier, sans servir : y revenir les retrouve. */
export const withFlow = (auth: OAuth2, flow: Flow): OAuth2 => ({ ...auth, flow, ...(flow === 'authorization_code' && { pkce: auth.pkce ?? {} }) })

export type TokenPlace = { kind: 'header' | 'query'; text: string }
export function tokenPlace({ tokenConfig }: OAuth2): TokenPlace {
  const { header, query } = tokenConfig?.placement ?? {}
  if ((header ?? null) === null && (query ?? null) !== null) return { kind: 'query', text: String(query) }
  return { kind: 'header', text: String(header ?? 'Bearer') }
}
export function withTokenPlace(auth: OAuth2, kind: TokenPlace['kind'], text: string): OAuth2 {
  const { header: _header, query: _query, ...placement } = auth.tokenConfig?.placement ?? {}
  return { ...auth, tokenConfig: { ...auth.tokenConfig, placement: { ...placement, [kind]: text } } }
}

const SHOWN = new Set(['type', 'flow', 'refreshTokenUrl', 'tokenConfig.placement', 'tokenConfig.source', 'settings.autoFetchToken', 'settings.autoRefreshToken', 'additionalParameters.authorizationRequest', 'additionalParameters.accessTokenRequest', 'additionalParameters.refreshTokenRequest', ...Object.values(FIELDS).flat().map((field) => field.replace('/', '.'))])
const GROUPS = ['credentials', 'resourceOwner', 'tokenConfig', 'settings', 'additionalParameters']
/** Réglages que le cœur emploie et que cet écran ne montre pas : le dire évite de chercher d'où vient un effet. */
export const others = (auth: OAuth2): Array<string> =>
  Object.entries(auth)
    .flatMap(([name, value]) => (GROUPS.includes(name) && isObject(value) ? Object.keys(value).map((inner) => `${name}.${inner}`) : [name]))
    .filter((name) => !SHOWN.has(name))
