// Aucun texte affiché en dur, aucune clé morte, aucun HTML injecté : lu dans les sources.

import { readdirSync, readFileSync } from 'node:fs'
import { join } from 'node:path'
import { fileURLToPath } from 'node:url'
import { parse } from 'svelte/compiler'
import { describe, expect, test } from 'vitest'
import fr from '../../../locales/fr.json'

const root = fileURLToPath(new URL('..', import.meta.url))
const files = readdirSync(root, { recursive: true, encoding: 'utf8' })
const contract = readFileSync(new URL('../../../docs/06-interface.md', import.meta.url), 'utf8')
const read = (name: string) => readFileSync(join(root, name), 'utf8')
const components = files.filter((name) => name.endsWith('.svelte'))
/** Rust ne montre un texte que dans une boîte du système. */
const shell = fileURLToPath(new URL('../../src-tauri/src', import.meta.url))
const rust = readdirSync(shell, { recursive: true }).map(String).filter((name) => name.endsWith('.rs') && !name.startsWith('tests')).map((name) => readFileSync(join(shell, name), 'utf8')).join('\n')
const sources = files.filter((name) => /\.(svelte|ts)$/.test(name) && !name.endsWith('.test.ts'))

/** Notations communes à toutes les langues. */
const NEUTRAL = ['host', 'ms', 'https://', '#RRGGBB', 'application/octet-stream', 'Secure', 'HttpOnly', 'SameSite']
const ATTRIBUTES = ['aria-label', 'title', 'placeholder', 'alt', 'label']

type Node = { type?: string; name?: string; data?: string; value?: unknown; fragment?: unknown }

function written(node: unknown, found: Array<string> = []): Array<string> {
  if (Array.isArray(node)) for (const child of node) written(child, found)
  else if (node && typeof node === 'object') {
    const { type, name, data, value } = node as Node
    if (type === 'Text' && data) found.push(data)
    if (type === 'Attribute' && !ATTRIBUTES.includes(name!)) return found
    if (type === 'Attribute') return written(value, found)
    if (type?.endsWith('Expression') || type === 'StyleDirective') return found
    for (const child of Object.values(node)) written(child, found)
  }
  return found
}

test('en français, la ponctuation double et les guillemets ne passent jamais seuls à la ligne', () => {
  const loose = Object.entries(fr).filter(([key, text]) => key.startsWith('ui.') && / [:;?!%»]|«[^\u00a0]|[^\u00a0]»|\u00a0{2}/.test(text))
  expect(loose).toEqual([])
})

test.each(components)('%s : tout texte passe par le catalogue', (name) => {
  const texts = written(parse(read(name), { modern: true }).fragment)
  const words = texts.map((text) => text.trim()).filter((text) => /\p{L}{2}/u.test(text) && !NEUTRAL.includes(text))
  expect(words).toEqual([])
})

describe('sources', () => {
  const all = sources.map(read).join('\n')

  test('chaque code du contrat a son texte', () => {
    expect(codes.size).toBeGreaterThan(10)
    expect([...codes].filter((code) => !(code in fr))).toEqual([])
  })
  test('aucun {@html} : le contenu d’une collection ou d’un serveur reste du texte', () => {
    expect(components.filter((name) => read(name).includes('{@html'))).toEqual([])
  })
  /** Codes que Rust peut rendre, cités par le contrat. */
  const codes = new Set([...contract.matchAll(/`(ui(?:\.[a-z_]+)+)`/g)].map((found) => found[1]!))

  test('chaque texte du catalogue sert', () => {
    const isUsed = (key: string) => {
      const base = key.replace(/\.(one|other)$/, '')
      return codes.has(key) || rust.includes(`"${key}"`) || all.includes(`'${base}'`) || all.includes(`\`${key.replace(/[^.]+$/, '')}$`)
    }
    expect(Object.keys(fr).filter((key) => key.startsWith('ui.') && !isUsed(key))).toEqual([])
  })
})
