// Premier endroit fautif d'un JSON, comme dans la maquette : position et ce qui manque.

import type { Failure } from '../types'

const TOKEN = /(?:true|false|null|-?(?:0|[1-9]\d*)(?:\.\d+)?(?:[eE][+-]?\d+)?|\{\{[^{}\n]+\}\})(?![\w.])|([{}[\],:])|("(?:\\(?:["\\/bfnrt]|u[0-9a-fA-F]{4})|[^"\\\u0000-\u001f])*")/y
const CLOSERS: Record<string, string> = { '}': 'brace', ']': 'bracket' }

function isJson(text: string): boolean {
  try {
    JSON.parse(text)
    return true
  } catch {
    return false
  }
}

/** Un texte vide n'a pas de défaut. Les `{{…}}` valent une valeur. */
export function jsonFault(text: string): Failure | null {
  const open: Array<string> = []
  let [at, end, expected, isFresh] = [0, 0, 'value', false]
  const fault = (what: string, where = at): Failure => {
    const before = text.slice(0, Math.max(0, where)).split('\n')
    return { code: 'convert.syntax', params: { line: String(before.length), column: String([...before.at(-1)!].length + 1), expected: what }, field: null }
  }
  if (!text.trim() || isJson(text)) return null
  for (;;) {
    at += text.slice(at).match(/^[ \t\r\n]*/)![0].length
    if (at === text.length) return expected === 'end' ? null : fault(CLOSERS[open.at(-1) ?? ''] ?? expected, end - 1)
    if (expected === 'comma' && text.slice(end, at).includes('\n') && !/[,}\]]/.test(text[at]!)) return fault('comma', end - 1)
    TOKEN.lastIndex = at
    const [token = '', mark, string] = TOKEN.exec(text) ?? []
    if (!token) return fault(text[at] === '"' ? 'quote' : expected)
    if (mark === '}' || mark === ']') {
      if (mark !== open.at(-1)) return fault(CLOSERS[open.at(-1) ?? ''] ?? expected)
      if (expected !== 'comma' && !isFresh) return text[end - 1] === ',' ? fault('no_comma', end - 1) : fault(expected)
      open.pop()
      expected = open.length ? 'comma' : 'end'
      isFresh = false
    } else if (mark === ',' && expected === 'comma') expected = open.at(-1) === '}' ? 'name' : 'value'
    else if (mark === ':' && expected === 'colon') expected = 'value'
    else if (string && expected === 'name') [expected, isFresh] = ['colon', false]
    else if (expected !== 'value' || mark === ',' || mark === ':') return fault(expected)
    else if (mark) {
      open.push(mark === '{' ? '}' : ']')
      expected = mark === '{' ? 'name' : 'value'
      isFresh = true
    } else [expected, isFresh] = [open.length ? 'comma' : 'end', false]
    end = at += token.length
  }
}
