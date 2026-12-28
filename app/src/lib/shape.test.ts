import { expect, test } from 'vitest'
import { authKind, misshapen } from './shape'

test.each([
  [{ http: { headers: 'oops' } }, '/http/headers'],
  [{ http: { headers: { Accept: 'x' } } }, '/http/headers'],
  [{ http: { headers: [null] } }, '/http/headers'],
  [{ http: { params: { page: 1 } } }, '/http/params'],
  [{ http: { headers: [{ name: 'A', value: { b: 1 } }] } }, '/http/headers'],
  [{ http: 'GET' }, '/http'],
  [{ http: { url: ['a'] } }, '/http/url'],
  [{ http: { body: 'texte' } }, '/http/body'],
  [{ http: { body: { type: 'form-urlencoded', data: 'a=1' } } }, '/http/body'],
  [{ http: { body: { type: 'multipart-form', data: { photo: 'a.png' } } } }, '/http/body'],
  [{ http: { body: { type: 'multipart-form', data: [{ name: 'photo', type: 'file', value: [{ a: 1 }] }] } } }, '/http/body'],
  [{ http: { body: { type: 'file', data: 'a.png' } } }, '/http/body'],
  [{ http: { body: { type: 'file', data: [{ filePath: ['a.png'] }] } } }, '/http/body'],
  [{ http: { auth: { token: 'x' } } }, '/http/auth'],
  [{ http: { auth: { type: 'oauth2', credentials: 'boutique' } } }, '/http/auth'],
  [{ http: { auth: { type: 'oauth2', tokenConfig: { placement: 'header' } } } }, '/http/auth'],
  [{ settings: 'x' }, '/settings'],
  [{ settings: { omitHeaders: 'Accept' } }, '/settings/omitHeaders'],
  [{ runtime: { scripts: [{ code: ['oops'] }] } }, '/runtime/scripts'],
  [{ runtime: { assertions: [null] } }, '/runtime/assertions'],
  [{ runtime: { variables: 'x' } }, '/runtime/variables'],
  [{ runtime: { variables: [{ name: 'a', value: [null] }] } }, '/runtime/variables'],
])('%j ne se montre pas en formulaire', (file, pointer) => {
  expect(misshapen(file)).toBe(pointer)
})

test('un fichier normal, incomplet ou d’un type inconnu convient', () => {
  for (const file of [
    {},
    { http: null },
    { http: { method: 'GET', url: 5, headers: null, params: [], auth: 'inherit', body: { type: 'multipart-form', data: [{ name: 'a' }] } } },
    { http: { headers: [{ name: 'X', value: 1, disabled: true }, {}], body: [{ title: 'a', selected: true, body: { type: 'json', data: '{}' } }, {}] } },
    { http: { body: { type: 'multipart-form', data: [{ name: 'a', type: 'file', value: ['a.png', '{{chemin}}'] }, { name: 'b', value: null }] } } },
    { http: { body: { type: 'file', data: [{ filePath: 'a.png', selected: true }, {}] }, auth: { type: 'oauth2', credentials: { clientId: 1 }, pkce: null } }, settings: { omitHeaders: ['Accept'] } },
    { http: { body: { type: 'inconnu', data: 5 } } },
    { http: { auth: { type: 'oauth2' }, body: { type: 'json' } }, runtime: { variables: [{ name: 'a', value: { type: 'number', data: 1 } }] } },
  ])
    expect(misshapen(file)).toBeNull()
})

test.each([
  ['folder', { request: { headers: 'oops' } }, '/request/headers'],
  ['collection', { request: { settings: { http: 5 } } }, '/request/settings/http'],
  ['environment', { variables: { host: 'x' } }, '/variables'],
  ['environment', { variables: [{ name: 'a', value: ['x'] }] }, '/variables'],
  ['folder', { request: { variables: [{ name: 'a', value: [null] }] } }, '/request/variables'],
  ['environment', { extends: [{ nom: 'a' }] }, '/extends'],
  ['environment', { color: '#FF0000', extends: 'Commun', variables: [{ name: 'a', value: [{ title: 'x', value: '1' }] }] }, null],
  ['folder', { info: { name: 'Clients' } }, null],
] as const)('%s : %j', (kind, file, pointer) => {
  expect(misshapen(file, kind)).toBe(pointer)
})

test('shows Negotiate for an ntlm auth whose domain says so, whatever its case', () => {
  expect(authKind({ type: 'ntlm', domain: ' Negotiate: ' })).toBe('negotiate')
  expect(authKind({ type: 'ntlm', domain: 'ATELIER' })).toBe('ntlm')
  expect(authKind({ type: 'ntlm' })).toBe('ntlm')
  expect(authKind('inherit')).toBe('inherit')
})
