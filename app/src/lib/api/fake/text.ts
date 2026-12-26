// Écriture et lecture de texte pour le faux cœur : juste de quoi montrer un fichier et relire ce qu'on en a fait.

import type { Failure } from '../types'

export const failure = (code: string, params: Record<string, string> = {}, field: string | null = null): Failure => ({ code, params, field })

/** Indente sans relire les valeurs : nombres et `{{…}}` ressortent intacts. */
export function indentJson(text: string): string {
  const tokens = text.match(/"(?:\\.|[^"\\])*"|\{\{[^{}]*\}\}|[{}[\],:]|[^\s{}[\],:"]+/g) ?? []
  const out: Array<string> = []
  let depth = 0
  const line = () => out.push('\n', '  '.repeat(depth))
  for (const [i, token] of tokens.entries()) {
    const before = tokens[i - 1]
    const isEmpty = (token === '}' && before === '{') || (token === ']' && before === '[')
    if (/^[}\]]$/.test(token)) {
      depth--
      if (!isEmpty) line()
    } else if (before && /^[{[,]$/.test(before)) line()
    out.push(token === ':' ? ': ' : token)
    if (/^[{[]$/.test(token)) depth++
  }
  return out.join('')
}

const scalar = (value: unknown) => (typeof value === 'string' && !/^[A-Za-zÀ-ÿ/][\wÀ-ÿ /.-]*$/.test(value) ? JSON.stringify(value) : String(value))

export function toYaml(value: unknown, indent = ''): string {
  const entry = (key: string, item: unknown, first = indent): string => {
    if (typeof item === 'string' && item.includes('\n')) return `${first}${key}: |-\n${item.replace(/^/gm, `${indent}  `)}\n`
    if (item === null || typeof item !== 'object') return `${first}${key}: ${scalar(item)}\n`
    const isEmpty = Object.keys(item).length === 0
    return isEmpty ? `${first}${key}: ${Array.isArray(item) ? '[]' : '{}'}\n` : `${first}${key}:\n${toYaml(item, `${indent}  `)}`
  }
  if (Array.isArray(value)) {
    return value
      .map((item) => (item && typeof item === 'object' ? toYaml(item, `${indent}  `).replace(`${indent}  `, `${indent}- `) : `${indent}- ${scalar(item)}\n`))
      .join('')
  }
  return Object.entries(value as object)
    .map(([key, item]) => entry(key, item))
    .join('')
}

const indentOf = (line: string) => line.length - line.trimStart().length

/** Lit ce que `toYaml` écrit, retouché à la main. shortcut: pas du YAML complet ; le vrai cœur a son analyseur. */
class Reader {
  #lines: Array<string>
  #at = 0

  constructor(text: string) {
    this.#lines = text.split('\n')
  }

  #fail(): never {
    throw failure('yaml.syntax', { line: String(this.#at + 1), column: String(indentOf(this.#lines[this.#at] ?? '') + 1) })
  }

  #scalar(raw: string): unknown {
    if (raw === '[]') return []
    if (raw === '{}') return {}
    if (!/^(?:"|(?:true|false|-?\d+(?:\.\d+)?)$)/.test(raw)) return raw
    try {
      return JSON.parse(raw)
    } catch {
      return this.#fail()
    }
  }

  /** Texte sur plusieurs lignes, après `|-`. */
  #literal(indent: number): string {
    const start = ++this.#at
    while (this.#at < this.#lines.length && (!this.#lines[this.#at]!.trim() || indentOf(this.#lines[this.#at]!) > indent)) this.#at++
    const lines = this.#lines.slice(start, this.#at--)
    return lines.map((line) => line.slice(indent + 2)).join('\n').trimEnd()
  }

  #entry(line: string, indent: number): [string, unknown] {
    const [, key = '', raw] = line.slice(indent).match(/^([\w$-]+):(?: (.*))?$/) ?? this.#fail()
    if (raw === '|-') return [key, this.#literal(indent)]
    if (raw !== undefined) return [key, this.#scalar(raw)]
    this.#at++
    const value = this.block(indentOf(this.#lines[this.#at] ?? ''))
    this.#at--
    return [key, value]
  }

  #element(rest: string, indent: number): unknown {
    if (!/^[\w$-]+:( |$)/.test(rest)) return this.#scalar(rest)
    this.#lines[this.#at] = `${' '.repeat(indent + 2)}${rest}`
    const value = this.block(indent + 2)
    this.#at--
    return value
  }

  block(indent: number): unknown {
    const isItem = (line: string) => line.slice(indent).startsWith('- ')
    const isList = isItem(this.#lines[this.#at] ?? '')
    const list: Array<unknown> = []
    const pairs: Array<[string, unknown]> = []
    for (; this.#at < this.#lines.length; this.#at++) {
      const line = this.#lines[this.#at]!
      if (!line.trim()) continue
      if (indentOf(line) < indent || (isList && !isItem(line))) break
      if (indentOf(line) > indent) this.#fail()
      if (isList) list.push(this.#element(line.slice(indent + 2), indent))
      else pairs.push(this.#entry(line, indent))
    }
    return isList ? list : Object.fromEntries(pairs)
  }
}

export const fromYaml = (text: string) => new Reader(text).block(0) as Record<string, unknown>
