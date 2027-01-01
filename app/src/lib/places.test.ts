import { expect, test } from 'vitest'
import { fileFailure, issuesAt, issuesElsewhere, placeOf, readAt, toldIn, writeAt, writeList, writeOrDrop } from './places'

const issue = (field: string | null) => ({ code: 'model.text', params: {}, field })

test('écrire un champ garde les autres, inconnus compris, et crée ce qui manque', () => {
  const file = { info: { name: 'Clients' }, request: { auth: 'inherit', inconnu: 1 } }
  expect(writeAt(file, '/request/settings/http', { timeout: 5 })).toEqual({ info: { name: 'Clients' }, request: { auth: 'inherit', inconnu: 1, settings: { http: { timeout: 5 } } } })
  expect(writeAt(file, '/request/auth', undefined)).toEqual({ info: { name: 'Clients' }, request: { inconnu: 1 } })
  expect(file.request.auth).toBe('inherit')
})

test('l’ordre des champs ne change pas quand l’un d’eux est réécrit', () => {
  expect(Object.keys(writeAt({ a: 1, b: 2, c: 3 }, '/b', 5))).toEqual(['a', 'b', 'c'])
})

test('lire à travers ce qui manque ou une liste', () => {
  const file = { variables: [{ name: 'a' }] }
  expect(readAt(file, '/variables/0/name')).toBe('a')
  expect(readAt(file, '/request/headers')).toBeUndefined()
})

test('un fichier joint refusé se dit à sa ligne, et nulle part ailleurs', () => {
  const refused = { ...issue('/http/body/data/2/value/1'), code: 'request.file_outside' }
  expect(fileFailure(refused, '/http/body/data/2')).toBe(refused)
  expect(fileFailure(refused, '/http/body/data/2/value/0')).toBeNull()
  // Une autre erreur du corps n'est pas l'affaire d'un fichier.
  expect(fileFailure({ ...refused, code: 'request.boundary' }, '/http/body/data/2')).toBeNull()
  expect(fileFailure(null, '/http/body')).toBeNull()
  // Sans ligne connue, il se dit en tête du volet.
  const vague = { ...refused, field: null }
  expect(fileFailure(vague, null)).toBe(vague)
  expect(fileFailure(vague, '/http/body')).toBeNull()
  expect(fileFailure(refused, null)).toBeNull()
})

test('un problème va à son volet ; celui qu’aucun champ ne porte se montre à part', () => {
  const issues = [issue('/request/headers/0/value'), issue('/request/headersx'), issue('/info/seq'), issue(null)]
  expect(issuesAt(issues, placeOf('folder', 'headers'))).toEqual([issues[0]])
  expect(issuesElsewhere('folder', issues)).toEqual(issues.slice(1))
  for (const kind of ['request', 'folder'] as const) expect(issuesElsewhere(kind, [issue('/info/tags')])).toEqual([])
  expect(issuesElsewhere('environment', [issue('/color'), issue('/variables/2/value')])).toEqual([])
})

test('un refus que son volet écrit déjà n’est qu’un renvoi ; tout autre se lit près de l’adresse', () => {
  expect(toldIn({ code: 'request.file_outside', params: {}, field: '/http/body/data/2/value/0' })).toBe('body')
  expect(toldIn({ code: 'request.auth_unsupported', params: {}, field: '/http/auth' })).toBe('auth')
  // Aucun écran n'écrit celui-ci à sa ligne : un renvoi le cacherait.
  expect(toldIn({ code: 'request.header_name', params: {}, field: '/http/headers/0/name' })).toBeNull()
  expect(toldIn({ code: 'request.url_host', params: {}, field: '/http/url' })).toBeNull()
  // Sans champ, le défaut est hérité, ou le cœur n'a pas su dire la ligne.
  expect(toldIn({ code: 'request.auth_unsupported_inherited', params: {}, field: null })).toBeNull()
})

test('un réglage retiré emporte les objets qui n’étaient là que pour lui', () => {
  const flow = '/extensions/bruno/scripts/flow'
  const file = { info: { name: 'a' } }
  expect(writeOrDrop(writeOrDrop(file, flow, 'sequential'), flow, undefined)).toEqual(file)
  const other = { extensions: { bruno: { ignore: ['.git'] } } }
  expect(writeOrDrop(writeOrDrop(other, flow, 'sequential'), flow, undefined)).toEqual(other)
})

test('une liste vidée ne laisse rien derrière elle', () => {
  const file = { http: { url: 'a' } }
  const filled = writeList(file, '/runtime/assertions', [{ expression: 'res.status' }])
  expect(filled).toEqual({ http: { url: 'a' }, runtime: { assertions: [{ expression: 'res.status' }] } })
  expect(writeList(filled, '/runtime/assertions', [])).toEqual(file)
  const other = { runtime: { assertions: [1], scripts: [2] } }
  expect(writeList(other, '/runtime/assertions', [])).toEqual({ runtime: { scripts: [2] } })
})
