import { expect, test } from 'vitest'
import { fromYaml, indentJson, toYaml } from './text'

test('la mise en forme garde les nombres et les variables', () => {
  expect(indentJson('{"a":[1.50,{{n}},[]],"b":{"c":"{x:\\"y"}}')).toBe('{\n  "a": [\n    1.50,\n    {{n}},\n    []\n  ],\n  "b": {\n    "c": "{x:\\"y"\n  }\n}')
})


test('un fichier écrit se relit', () => {
  const file = {
    info: { name: 'Créer', type: 'http' },
    http: { url: '{{host}}/a?b=1', headers: [{ name: 'Accept', value: '*/*' }, { name: 'X', value: '1', disabled: true }], body: { type: 'json', data: '{\n  "a": 1\n}' } },
    vide: [],
  }
  expect(fromYaml(toYaml(file))).toEqual(file)
  expect(() => fromYaml('http:\n  url: "{{host}}')).toThrow(expect.objectContaining({ params: { line: '2', column: '3' } }))
})
