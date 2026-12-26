import { expect, test } from 'vitest'
import { asPlain, asSecret, chooseVariant, clearAt, employedAt, isPlain, maskOf, textOf, typeOf, withText } from './variables'

const variants = { name: 'host', value: [{ title: 'Paris', value: 'a' }, { title: 'Lyon', selected: true, value: { type: 'string', data: 'b' } }], inconnu: 1 }

test('la valeur montrée est celle que le cœur emploie', () => {
  expect(textOf({ name: 'a', value: 5 })).toBe('5')
  expect(textOf({ name: 'a', value: { type: 'number', data: '20' } })).toBe('20')
  expect(textOf(variants)).toBe('b')
  expect(textOf({ ...variants, value: [{ title: 'x', value: 'premier' }, { title: 'y', value: 'second' }] })).toBe('premier')
  expect(textOf({ name: 'vide', value: [] })).toBe('')
  expect(textOf({ name: 'abîmée', value: [null] as unknown as typeof variants.value })).toBe('')
  expect([isPlain({ name: 'a' }), isPlain(variants), isPlain({ name: 'a', secret: true })]).toEqual([true, false, false])
})

test('entre deux lignes du même nom, celle que le cœur emploie : active, la dernière secrète, sinon la dernière', () => {
  const [plain, secret, off] = [{ name: 'a', value: '1' }, { name: 'a', secret: true }, { name: 'a', value: '2', disabled: true }]
  expect(employedAt([off, plain, { name: 'b' }, off], 'a')).toBe(1)
  expect(employedAt([plain, plain], 'a')).toBe(1)
  expect(employedAt([secret, plain], 'a')).toBe(0)
  expect(employedAt([secret, secret, plain], 'a')).toBe(1)
  expect(employedAt([off, { ...secret, disabled: true }], 'a')).toBe(-1)
  // Une case illisible (`disabled: oui`) compte comme active, comme dans le cœur.
  expect(employedAt([{ name: 'a', disabled: 'oui' as unknown as boolean }], 'a')).toBe(0)
})

test('taper garde le type, les autres variantes et les champs inconnus', () => {
  expect(withText({ name: 'a', value: { type: 'number', data: '20' } }, '21')).toEqual({ name: 'a', value: { type: 'number', data: '21' } })
  expect(withText(variants, 'c')).toEqual({ name: 'host', value: [{ title: 'Paris', value: 'a' }, { title: 'Lyon', selected: true, value: { type: 'string', data: 'c' } }], inconnu: 1 })
})

test('une seule variante est choisie à la fois', () => {
  expect(chooseVariant(variants, 0).value).toEqual([{ title: 'Paris', selected: true, value: 'a' }, { title: 'Lyon', value: { type: 'string', data: 'b' } }])
})

test('en secret puis retour : la valeur quitte la déclaration, le type et la description restent', () => {
  const typed = { name: 'port', value: { type: 'number', data: '8080' }, description: 'x', disabled: true }
  const secret = asSecret(typed)
  expect(secret).toEqual({ name: 'port', secret: true, type: 'number', description: 'x', disabled: true })
  expect(asPlain(secret, '8080')).toEqual(typed)
  expect(asPlain(asSecret({ name: 'a', value: 'x' }), 'x')).toEqual({ name: 'a', value: 'x' })
  expect(typeOf({ name: 'a', value: 'x' })).toBe('')
})

test('le repère d’une valeur en clair se reconnaît, une variable ordinaire non', () => {
  expect(maskOf('{{$masked:/variables/0/value}}')).toBe('$masked:/variables/0/value')
  expect(maskOf('{{jeton}}')).toBeNull()
  expect(maskOf('a {{$masked:/x}}')).toBeNull()
  const headers = [{ name: 'Accept', value: 'x' }, { name: 'Cookie', value: '{{$masked:/http/headers/1/value}}' }]
  expect(clearAt(headers, '/http/headers')).toEqual(['/http/headers/1/value'])
  expect(clearAt({ type: 'bearer', token: '{{jeton}}' }, '/http/auth')).toEqual([])
})
