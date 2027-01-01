import { expect, test } from 'vitest'
import type { OAuth2 } from './api'
import { fieldsOf, listsOf, others, pkceOf, tokenPlace, withFlow, withList, withPkce, withTokenPlace } from './oauth'

const auth = (more: Partial<OAuth2> = {}): OAuth2 => ({ type: 'oauth2', ...more })

test('chaque parcours n’a que ses champs', () => {
  expect(fieldsOf(auth({ flow: 'client_credentials' }))).not.toContain('callbackUrl')
  expect(fieldsOf(auth({ flow: 'resource_owner_password_credentials' }))).toContain('resourceOwner/password')
  expect(fieldsOf(auth({ flow: 'implicit' }))).not.toContain('accessTokenUrl')
  expect(fieldsOf(auth({ flow: 'autre' as 'implicit' }))).toEqual([])
  expect(fieldsOf(auth())).toEqual([])
  // Un mot du langage, écrit par un fichier, n'est pas un parcours.
  expect(fieldsOf(auth({ flow: 'constructor' as 'implicit' }))).toEqual([])
})

test('PKCE sert tant que le fichier ne le coupe pas', () => {
  expect(pkceOf(auth())).toBe('S256')
  expect(pkceOf(auth({ pkce: {} }))).toBe('S256')
  expect(pkceOf(auth({ pkce: { method: 'plain' } }))).toBe('plain')
  expect(pkceOf(auth({ pkce: { method: 'S256', disabled: true } }))).toBe('off')
  expect(withPkce(auth({ pkce: { disabled: true, inconnu: 1 } }), 'S256').pkce).toEqual({ inconnu: 1, method: 'S256' })
  expect(withPkce(auth({ pkce: { method: 'plain' } }), 'off').pkce).toEqual({ method: 'plain', disabled: true })
})

test('passer au code écrit PKCE dans le fichier : Bruno, sans cette clé, s’en passerait', () => {
  expect(withFlow(auth({ scope: 'lire' }), 'authorization_code')).toEqual({ type: 'oauth2', scope: 'lire', flow: 'authorization_code', pkce: {} })
  expect(withFlow(auth({ pkce: { disabled: true } }), 'authorization_code').pkce).toEqual({ disabled: true })
  expect(withFlow(auth(), 'implicit').pkce).toBeUndefined()
})

test('place du jeton : l’en-tête l’emporte, comme dans le cœur, et une seule reste écrite', () => {
  expect(tokenPlace(auth())).toEqual({ kind: 'header', text: 'Bearer' })
  expect(tokenPlace(auth({ tokenConfig: { placement: { header: '' } } }))).toEqual({ kind: 'header', text: '' })
  expect(tokenPlace(auth({ tokenConfig: { placement: { query: 'cle' } } }))).toEqual({ kind: 'query', text: 'cle' })
  expect(tokenPlace(auth({ tokenConfig: { placement: { header: 'Bot', query: 'cle' } } }))).toEqual({ kind: 'header', text: 'Bot' })
  expect(withTokenPlace(auth({ tokenConfig: { id: 'principal', placement: { header: 'Bot' } } }), 'query', 'cle').tokenConfig).toEqual({ id: 'principal', placement: { query: 'cle' } })
})

test('ce que l’écran ne montre pas se nomme', () => {
  const file = auth({ flow: 'client_credentials', refreshTokenUrl: 'x', additionalParameters: { accessTokenRequest: [], autre: 1 }, tokenConfig: { id: 'a', source: 'id_token', placement: {} }, settings: { autoFetchToken: true, autoRefreshToken: true } })
  expect(others(file)).toEqual(['additionalParameters.autre', 'tokenConfig.id'])
  expect(others(auth({ flow: 'implicit', scope: 'a', credentials: { clientId: 'b' } }))).toEqual([])
})

test('le renouvellement n’a son adresse et ses paramètres que s’il sert, ou s’ils sont déjà écrits', () => {
  const code = auth({ flow: 'authorization_code' })
  const renewed = { ...code, settings: { autoRefreshToken: true } }
  expect(fieldsOf(code)).not.toContain('refreshTokenUrl')
  expect(fieldsOf(renewed)).toContain('refreshTokenUrl')
  expect(fieldsOf({ ...code, refreshTokenUrl: 'https://a.example' })).toContain('refreshTokenUrl')
  expect(listsOf(code)).toEqual(['authorizationRequest', 'accessTokenRequest'])
  expect(listsOf(renewed)).toEqual(['authorizationRequest', 'accessTokenRequest', 'refreshTokenRequest'])
  expect(listsOf({ ...code, additionalParameters: { refreshTokenRequest: [{ name: 'a' }] } })).toContain('refreshTokenRequest')
  // Aucun jeton à renouveler, aucune demande au serveur de jetons.
  expect(listsOf({ ...renewed, flow: 'implicit' })).toEqual(['authorizationRequest'])
  expect(fieldsOf({ ...renewed, flow: 'implicit' })).not.toContain('refreshTokenUrl')
  expect(listsOf(auth())).toEqual([])
})

test('ajouter un paramètre puis le retirer ne laisse rien dans le fichier', () => {
  const file = auth({ flow: 'client_credentials' })
  const added = withList(file, 'accessTokenRequest', [{ name: 'audience', value: 'api', placement: 'body' }])
  expect(added.additionalParameters).toEqual({ accessTokenRequest: [{ name: 'audience', value: 'api', placement: 'body' }] })
  expect(withList(added, 'accessTokenRequest', [])).toEqual(file)
})
