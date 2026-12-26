import { expect, test } from 'vitest'
import { difference, jsonTokens } from './editor'

const applied = (before: string, after: string) => {
  const change = difference(before, after)
  return change ? before.slice(0, change.from) + change.insert + before.slice(change.to) : before
}

test.each([
  ['abc', 'abc'],
  ['abc', 'abXc'],
  ['aaa', 'aa'],
  ['aa', 'aaa'],
  ['', 'x'],
  ['abcabc', 'abc'],
  ['{"a":1}', '{\n  "a": 1\n}'],
])('%j devient %j par un seul remplacement', (before, after) => {
  expect(applied(before, after)).toBe(after)
})

test('seul le passage changé est remplacé', () => {
  expect(difference('un deux trois', 'un DEUX trois')).toEqual({ from: 3, to: 7, insert: 'DEUX' })
})

test.each([
  ['  "nom" : "a\\"b: 1",', ['"nom"=key', '"a\\"b: 1"=string', ',=punctuation']],
  ['[-1.5e+3, true, null]', ['[=punctuation', '-1.5e+3=number', ',=punctuation', 'true=word', ',=punctuation', 'null=word', ']=punctuation']],
  ['{{hote}} "sans fin', ['{{=punctuation', '}}=punctuation', '"sans fin=string']],
])('couleurs de %j', (text, expected) => {
  expect(jsonTokens(text).map(({ from, to, kind }) => `${text.slice(from, to)}=${kind}`)).toEqual(expected)
})
