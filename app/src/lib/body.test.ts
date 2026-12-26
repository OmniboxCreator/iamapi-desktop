import { expect, test } from 'vitest'
import type { Body, RequestFile } from './api'
import { bodyOf, bodyPlace, currentBody, remember, withBody, withContentType } from './body'

const JSON_HEADER = { name: 'content-type', value: 'application/json', inconnu: 1 }
const other = { name: 'Accept', value: '*/*' }

test.each([
  ['json', 'application/json'],
  ['xml', 'application/xml'],
  ['text', 'text/plain'],
  ['form-urlencoded', 'application/x-www-form-urlencoded'],
] as const)('le type %s s’annonce lui-même', (type, value) => {
  expect(withContentType([other, JSON_HEADER], type)).toEqual([other, { ...JSON_HEADER, value }])
  expect(withContentType([other], type)).toEqual([{ name: 'Content-Type', value }, other])
})

test('sans corps, l’en-tête que ce menu écrit s’en va ; une valeur choisie à la main reste', () => {
  expect(withContentType([JSON_HEADER, other], 'none')).toEqual([other])
  expect(withContentType([other], 'none')).toEqual([other])
  const own = { name: 'Content-Type', value: 'application/vnd.api+json' }
  for (const type of ['none', 'form-urlencoded', 'json'] as const) expect(withContentType([own], type)).toEqual([own])
})

test('un formulaire de fichiers et un fichier laissent le cœur écrire leur en-tête', () => {
  for (const type of ['multipart-form', 'file'] as const) {
    expect(withContentType([JSON_HEADER, other], type)).toEqual([other])
    expect(withContentType([{ name: 'Content-Type', value: 'image/png' }], type)).toHaveLength(1)
  }
})

test('un type écrit avec ses paramètres suit aussi, et les garde', () => {
  const written = { name: 'Content-Type', value: 'Application/JSON; charset=utf-8' }
  expect(withContentType([written], 'form-urlencoded')).toEqual([{ ...written, value: 'application/x-www-form-urlencoded; charset=utf-8' }])
  expect(withContentType([written], 'none')).toEqual([])
  const own = { ...written, value: 'application/vnd.api+json; charset=utf-8' }
  expect(withContentType([own], 'none')).toEqual([own])
})

test('le texte et les champs se retrouvent après un détour par un autre type', () => {
  const json: Body = { type: 'json', data: '{"a": 1}' }
  const form: Body = { type: 'form-urlencoded', data: [{ name: 'nom', value: 'Zoé' }] }
  const written = remember(remember({}, json), form)
  expect(bodyOf('none', written)).toEqual({ type: 'none' })
  expect(bodyOf('json', written)).toEqual(json)
  expect(bodyOf('xml', written)).toEqual({ type: 'xml', data: '{"a": 1}' })
  expect(bodyOf('form-urlencoded', written)).toEqual(form)
  expect(remember(written, { type: 'none' })).toBe(written)
  const parts = { type: 'multipart-form', data: [{ name: 'photo', type: 'file', value: ['a.png'] }] } as Body
  expect(bodyOf(parts.type, remember(written, parts))).toBe(parts)
  expect(bodyOf('json', {})).toEqual({ type: 'json', data: '{\n  \n}' })
})

test('joindre un fichier à un formulaire déjà rempli garde ses champs', () => {
  const written = remember({}, { type: 'form-urlencoded', data: [{ name: 'nom', value: 'Zoé', disabled: true }] })
  expect(bodyOf('multipart-form', written)).toEqual({ type: 'multipart-form', data: [{ name: 'nom', value: 'Zoé', disabled: true, type: 'text' }] })
  expect(bodyOf('file', written)).toEqual({ type: 'file', data: [] })
})

test('seule la variante choisie change', () => {
  const file: RequestFile = { http: { url: '/a', body: [{ title: 'A' }, { title: 'B', selected: true, body: { type: 'text', data: 'b' } }] } }
  expect(currentBody(file)).toEqual({ type: 'text', data: 'b' })
  expect(withBody(file, { type: 'none' }).http).toEqual({ url: '/a', body: [{ title: 'A' }, { title: 'B', selected: true, body: { type: 'none' } }] })
  expect(currentBody({})).toEqual({ type: 'none' })
  expect([file, { http: { body: { type: 'none' } } } as RequestFile, {}].map(bodyPlace)).toEqual(['/http/body/1/body', '/http/body', '/http/body'])
})
