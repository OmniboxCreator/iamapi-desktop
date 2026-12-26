import { expect, test } from 'vitest'
import type { Param } from './api'
import { fromVariables, hasPlainText, onlyReference, pieces, schemeOwner } from './template'
import { paramsOf, readParams, withParams, writeParams } from './url'

const line = (name: string, value: string, more: Partial<Param> = {}): Param => ({ name, value, type: 'query', ...more })

test('le tableau reflète l’adresse', () => {
  expect(readParams('{{host}}/clients?page=1&tri=a=b&vide#bas', [])).toEqual([
    line('page', '1'),
    line('tri', 'a=b'),
    line('vide', ''),
  ])
})

test('une variable peut contenir ? & = ou #', () => {
  expect(readParams('{{a?b#c}}/x?q={{d&e=f}}', [])).toEqual([line('q', '{{d&e=f}}')])
})

test('une ligne désactivée garde sa place et ne part pas', () => {
  const lines = [line('a', '1'), line('b', '2', { disabled: true }), line('c', '3')]
  const url = writeParams('/x?ancien=1#f', lines)
  expect(url).toBe('/x?a=1&c=3#f')
  expect(readParams(url, lines)).toEqual(lines)
})

test('une description suit sa ligne', () => {
  const lines = [line('page', '1', { description: 'rang' })]
  expect(readParams('/x?page=2', lines)).toEqual([line('page', '2', { description: 'rang' })])
  expect(readParams('/x?taille=2', lines)).toEqual([line('taille', '2')])
})

test('une valeur saisie dans le tableau ne crée pas un autre paramètre', () => {
  const url = writeParams('/x', [line('q', 'a&b#c={{v&w}}'), line('n=m', '1')])
  expect(url).toBe('/x?q=a%26b%23c={{v&w}}&n%3Dm=1')
  expect(readParams(url, [])).toHaveLength(2)
})

test('les :nom du chemin ont leur ligne', () => {
  const lines = readParams('/clients/:id/factures/:id', [line('id', '4182', { type: 'path' })])
  expect(lines).toEqual([line('id', '4182', { type: 'path' })])
  expect(readParams('http://localhost:8080/a', [])).toEqual([])
})

test('repérer les variables d’un texte', () => {
  expect(pieces('{{host}}/a{{ b }}')).toEqual([
    { text: '{{host}}', name: 'host' },
    { text: '/a', name: null },
    { text: '{{ b }}', name: 'b' },
  ])
  expect(onlyReference(' {{jeton}} ')).toBe('jeton')
  expect(onlyReference('Bearer {{jeton}}')).toBeNull()
})

test('une valeur en clair se voit même à côté d’une variable', () => {
  expect(['{{jeton}}', 'Bearer {{jeton}}', '', ' {{a}} {{b}} '].map(hasPlainText)).toEqual([false, false, false, false])
  expect(['S3cret!{{suffixe}}', 'Bearer eyJ', 'session=x; lang={{l}}'].map(hasPlainText)).toEqual([true, true, true])
})

test('l’adresse réelle montre ce qui vient d’une variable', () => {
  const shown = (written: string, real: string) => fromVariables(written, real).map((part) => (part.isVariable ? `[${part.text}]` : part.text)).join('')
  expect(shown('{{host}}/clients', 'https://a.example/clients')).toBe('[https://a.example]/clients')
  expect(shown('localhost/{{id}}/x', 'http://localhost/42/x')).toBe('http://localhost/[42]/x')
  expect(shown('{{host}}', 'https://a.example')).toBe('[https://a.example]')
  expect(shown('/a b', 'http://h/a%20b')).toBe('http://h/a%20b')
})

test('l’adresse fait foi quand le fichier ne s’accorde pas avec elle', () => {
  const pairs = (url: string, written: Array<Param> = []) => paramsOf(url, written).map((param) => [param.name, param.value])
  expect(pairs('localhost/clients?page=2&par_page=5')).toEqual([['page', '2'], ['par_page', '5']])
  expect(pairs('/a?page=3', [{ name: 'page', value: '2' }])).toEqual([['page', '3']])
  expect(pairs('/a/:id', [])).toEqual([['id', '']])
  expect(pairs('/a', [{ name: 'page', value: '2' }])).toEqual([])
})

test('une ligne en cours de saisie reste, même si l’adresse ne la montre pas encore', () => {
  for (const [url, written] of [
    ['/a?q=', [{ name: 'q', value: '' }, { name: '', value: '' }]],
    ['/a?x=1%262', [{ name: 'x', value: '1&2' }]],
    ['/a?x=1', [{ name: 'x', value: '1' }, { name: 'y', value: '2', disabled: true }]],
  ] as Array<[string, Array<Param>]>)
    expect(paramsOf(url, written)).toBe(written)
})

test('le schéma se change dans la variable qui le porte, pas devant elle', () => {
  const values: Record<string, string | null> = { host: 'https://recette.example', nu: 'localhost:8080', cache: null }
  const owner = (url: string) => schemeOwner(url, (name) => values[name])
  expect(['{{host}}/a', ' {{ host }}/a', '{{cache}}/a'].map(owner)).toEqual(['host', 'host', 'cache'])
  expect(['{{nu}}/a', 'http://{{host}}/a', 'localhost/{{host}}', '/a', '{{absente}}/a'].map(owner)).toEqual([null, null, null, null, null])
})

test('la clé `params` n’apparaît qu’avec une ligne, et part avec la dernière', () => {
  const page: Param = { name: 'page', value: '1', type: 'query' }
  expect(withParams({ method: 'GET', url: '/a' }, '/b', [])).toEqual({ method: 'GET', url: '/b' })
  expect(withParams({ url: '/a' }, '/a?page=1', [page])).toEqual({ url: '/a?page=1', params: [page] })
  expect(withParams({ url: '/a?page=1', params: [page] }, '/a', [])).toEqual({ url: '/a' })
  // Déjà écrite vide dans le fichier : rien ne change de ce côté.
  expect(withParams({ url: '/a', params: [] }, '/b', [])).toEqual({ url: '/b', params: [] })
})

test('une case illisible compte comme active, comme dans le cœur : la ligne ne se dédouble pas', () => {
  const page = { name: 'page', value: '1', type: 'query' as const, disabled: 'non' as unknown as boolean }
  expect(paramsOf('/x?page=1', [page])).toHaveLength(1)
})
