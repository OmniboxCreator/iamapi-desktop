import { expect, test } from 'vitest'
import { jsonFault } from './json'

test.each([
  ['{\n  "a": 12.5\n  "b": 1\n}', '2:11 comma'],
  ['{"a": 1,}', '1:8 no_comma'],
  ['{"a" 1}', '1:6 colon'],
  ['{a: 1}', '1:2 name'],
  ['{"a": "x}', '1:7 quote'],
  ['[1, 2', '1:5 bracket'],
  ['{"é": [1}', '1:9 bracket'],
  ['{"a": tru}', '1:7 value'],
  ['{} x', '1:4 end'],
])('%s', (text, wanted) => {
  const { line, column, expected } = jsonFault(text)!.params
  expect(`${line}:${column} ${expected}`).toBe(wanted)
})

test('un JSON valide, vide ou avec des variables n’a pas de défaut', () => {
  for (const text of ['', ' \n', '{}', '[]', '{"a": [1, {"b": null}], "c": "é\\n"}', '{"a": {{remise}}, "b": "{{magasin}}"}', '-1.5e3']) expect(jsonFault(text)).toBeNull()
})
