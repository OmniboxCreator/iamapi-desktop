import { describe, expect, test } from 'vitest'
import type { Variable } from './api'
import { matching, openReference, suggestions } from './complete'

/** `|` : le curseur. */
const at = (written: string) => {
  const caret = written.indexOf('|')
  return openReference(written.replace('|', ''), caret)
}
const replaced = (written: string, name: string) => {
  const text = written.replace('|', '')
  const found = at(written)
  return found && `${text.slice(0, found.from)}{{${name}}}${text.slice(found.to)}`
}

describe('référence en cours de frappe', () => {
  test('ouverte par deux accolades, jusqu’à la fermeture', () => {
    expect(at('https://{{ho|')).toEqual({ from: 8, to: 12, typed: 'ho' })
    expect(at('{{|')).toMatchObject({ typed: '' })
    expect(['{ho|', '{{host}}|', 'a}}|', '|{{host}}', ''].map(at)).toEqual([null, null, null, null, null])
  })

  test('accepter ne double pas les accolades, et ne mange pas la suite', () => {
    expect(replaced('{{|', 'host')).toBe('{{host}}')
    expect(replaced('{{ho|/clients', 'host')).toBe('{{host}}/clients')
    expect(replaced('{{ho|st}}/clients', 'hote')).toBe('{{hote}}/clients')
    expect(replaced('{{|}}/a', 'host')).toBe('{{host}}/a')
    expect(replaced('{{ho|/a?b={{c}}', 'host')).toBe('{{host}}/a?b={{c}}')
    expect(replaced('  "a": "{{ho|", "b": 1', 'host')).toBe('  "a": "{{host}}", "b": 1')
  })

  test('les accolades d’un objet JSON sur une ligne restent les siennes', () => {
    expect(replaced('{"a":{"b":{{ho|}}', 'n')).toBe('{"a":{"b":{{n}}}}')
    expect(replaced('{"a":{"b":"{{ho|"}}', 'n')).toBe('{"a":{"b":"{{n}}"}}')
    expect(replaced('{"a":{{ho|}}}', 'n')).toBe('{"a":{{n}}}')
  })
})

const variable = (name: string, more: Partial<Variable> = {}): Variable => ({ name, value: 'x', written: 'x', secret: false, missing: false, origin: { level: 'collection', name: '', path: '' }, shadows: [], ...more })
const table = (...names: Array<string>) => new Map(names.map((name) => [name, variable(name)]))

test('le début du nom d’abord, puis le reste ; ni accent ni majuscule à respecter', () => {
  const found = (typed: string) => matching(table('email_hôte', 'host', 'hote_admin', 'Hôtel'), typed).map(({ name }) => name)
  expect(found('hot')).toEqual(['hote_admin', 'Hôtel', 'email_hôte'])
  expect(found('')).toHaveLength(4)
  expect(found('zz')).toEqual([])
})

test('en-têtes : noms, puis valeurs du nom choisi ; rien une fois le mot entier', () => {
  expect(suggestions('header-name', 'accept')).toEqual(['Accept-Charset', 'Accept-Encoding', 'Accept-Language'])
  expect(suggestions('header-name', 'type')).toContain('Content-Type')
  expect(suggestions('header-value:content-TYPE', 'json')).toContain('application/json')
  expect(suggestions('header-value:X-Inconnu', 'a')).toEqual([])
  expect(suggestions('content-type', 'png')).toEqual(['image/png'])
  expect(suggestions('', 'a')).toEqual([])
})

test('un en-tête au nom d’un mot du langage n’a rien à proposer', () => {
  expect(suggestions('header-value:constructor', 'x')).toEqual([])
  expect(suggestions('header-value:toString', '')).toEqual([])
})
