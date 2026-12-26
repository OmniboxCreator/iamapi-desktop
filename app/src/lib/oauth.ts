// Configuration OAuth 2.0 d'un fichier : parcours, champs de chacun, PKCE et place du jeton. Fonctions pures.

import type { OAuth2 } from './api'
import { isObject } from './places'

export type Flow = NonNullable<OAuth2['flow']>
export const FLOWS: Array<Flow> = ['client_credentials', 'authorization_code', 'resource_owner_password_credentials', 'implicit']

/** Champs que lit `core::oauth` pour chaque parcours, dans l'ordre de l'écran. */
const FIELDS: Record<Flow, Array<string>> = {
  client_credentials: ['accessTokenUrl', 'credentials/clientId', 'credentials/clientSecret', 'credentials/placement', 'scope'],
  resource_owner_password_credentials: ['accessTokenUrl', 'resourceOwner/username', 'resourceOwner/password', 'credentials/clientId', 'credentials/clientSecret', 'credentials/placement', 'scope'],
  authorization_code: ['authorizationUrl', 'accessTokenUrl', 'callbackUrl', 'credentials/clientId', 'credentials/clientSecret', 'credentials/placement', 'scope', 'state', 'pkce'],
  implicit: ['authorizationUrl', 'callbackUrl', 'credentials/clientId', 'scope', 'state'],
}
export const fieldsOf = ({ flow }: OAuth2): Array<string> => (flow && Object.hasOwn(FIELDS, flow) ? FIELDS[flow] : [])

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

const SHOWN = new Set(['type', 'flow', 'tokenConfig.placement', ...Object.values(FIELDS).flat().map((field) => field.replace('/', '.'))])
const GROUPS = ['credentials', 'resourceOwner', 'tokenConfig', 'settings']
/** Réglages que le cœur emploie et que cet écran ne montre pas : le dire évite de chercher d'où vient un effet. */
export const others = (auth: OAuth2): Array<string> =>
  Object.entries(auth)
    .flatMap(([name, value]) => (GROUPS.includes(name) && isObject(value) ? Object.keys(value).map((inner) => `${name}.${inner}`) : [name]))
    .filter((name) => !SHOWN.has(name))
