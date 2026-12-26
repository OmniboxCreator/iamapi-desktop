import { readFileSync } from 'node:fs'
import { describe, expect, test } from 'vitest'
import { contrast, derive, environmentLook, type Look, mix, PRESETS, type Scheme } from './color'

/** Les vraies variables, lues dans la feuille de style. */
const css = readFileSync(new URL('../app.css', import.meta.url), 'utf8')
const blockOf = (scheme: Scheme) => css.match(new RegExp(`\\[data-theme='${scheme}'\\] \\{([^}]*)\\}`))![1]!
function variables(scheme: Scheme): Record<string, string> {
  const block = blockOf(scheme)
  return Object.fromEntries([...block.matchAll(/--([\w-]+): (#[0-9A-F]{6});/g)].map((m) => [m[1]!, m[2]!]))
}

const TEXTS = ['text', 'text2', 'text3', 'good', 'bad', 'warn', 'get', 'post', 'put', 'delete']
const SYNTAX = ['key', 'string', 'number', 'word', 'punctuation']
const surfaces = (v: Record<string, string>) => ['bg0', 'bg1', 'bg2', 'bg3', 'bg4'].map((name) => v[name]!)

const environments = [
  null,
  ...['Local', 'Recette', 'Production', 'Préproduction', 'Démo', 'Client Lyon', 'QA', 'Formation'].map((name) => ({ name, color: null })),
  ...['#000000', '#FFFFFF', '#808080', '#FF0000', '#0000FF', '#FFFF00', '#123456', '#7F7F00'].map((color) => ({ name: 'Choisie', color })),
]

describe.each(['dark', 'light'] as const)('thème %s', (scheme) => {
  const v = variables(scheme)

  test('textes : 4,5:1 sur chaque fond', () => {
    for (const name of TEXTS) for (const background of surfaces(v)) expect(contrast(v[name]!, background), `${name} sur ${background}`).toBeGreaterThanOrEqual(4.5)
    for (const name of SYNTAX) for (const background of [v.bg2!, v.bg3!]) expect(contrast(v[name]!, background), `${name} sur ${background}`).toBeGreaterThanOrEqual(4.5)
    for (const name of ['bad', 'text']) expect(contrast(v[name]!, v['bad-tint']!), `${name} sur bad-tint`).toBeGreaterThanOrEqual(4.5)
  })

  test('texte sélectionné : 4,5:1, et une sélection qui se voit', () => {
    const [, r, g, b, share] = blockOf(scheme).match(/--selection: rgba\((\d+), (\d+), (\d+), ([\d.]+)\)/)!
    const color = `#${[r, g, b].map((part) => Number(part).toString(16).padStart(2, '0')).join('')}`
    const selected = (background: string) => mix(background, color, Number(share))
    expect(css).toMatch(/::selection \{ background: var\(--selection\); color: var\(--text\) \}/)
    for (const background of surfaces(v)) expect(contrast(v.text!, selected(background)), background).toBeGreaterThanOrEqual(4.5)
    expect(contrast(selected(v.bg2!), v.bg2!)).toBeGreaterThan(1.25)
  })

  test('contours utiles et repères : 3:1', () => {
    for (const name of ['edge-strong', 'focus']) for (const background of surfaces(v)) expect(contrast(v[name]!, background), `${name} sur ${background}`).toBeGreaterThanOrEqual(3)
    // Marque des séparateurs, seule trace visible d'une commande : posée sur le trait, entre deux volets.
    for (const name of ['bg1', 'bg2']) expect(contrast(v['edge-strong']!, v[name]!), name).toBeGreaterThanOrEqual(3)
    for (const name of ['network', 'waiting']) expect(contrast(v[name]!, v.bg3!), name).toBeGreaterThanOrEqual(3)
  })

  test.each(environments.map((environment) => [environment?.color ?? environment?.name ?? 'aucun', environment] as const))('environnement %s', (_, environment) => {
    const look: Look = environmentLook(environment, scheme)
    expect(contrast(look.ink, look.fill), 'texte sur l’aplat').toBeGreaterThanOrEqual(4.5)
    for (const background of [...surfaces(v), look.tint]) {
      expect(contrast(look.text, background), `texte de couleur sur ${background}`).toBeGreaterThanOrEqual(4.5)
      expect(contrast(look.line, background), `trait sur ${background}`).toBeGreaterThanOrEqual(3)
    }
    expect(contrast(v.text!, look.tint), 'texte sur le fond teinté').toBeGreaterThanOrEqual(4.5)
  })
})

test('les trois environnements courants gardent la couleur de la maquette, « préproduction » n’est pas la production', () => {
  const icon = (name: string) => environmentLook({ name, color: null }, 'dark').icon
  expect(['Local', 'dev', 'Recette', 'staging', 'Préproduction', 'pre-prod', 'Production', 'PROD'].map(icon)).toEqual([
    'local', 'local', 'staging', 'staging', 'staging', 'staging', 'production', 'production',
  ])
  expect(environmentLook({ name: 'Production', color: null }, 'dark')).toBe(PRESETS.dark.production)
})

test('la couleur par défaut d’un autre nom est stable, et la couleur choisie l’emporte', () => {
  const look = (color: string | null) => environmentLook({ name: 'Client Lyon', color }, 'dark')
  expect(look(null)).toEqual(look(null))
  expect(look('#FF00FF').fill).toBe('#FF00FF')
  expect(look('red; background: url(x)')).toEqual(look(null))
})

test('la pastille montre la couleur qu’elle nomme, dans les deux thèmes ; celles de la maquette sont reprises', () => {
  const picked = (color: string, scheme: Scheme) => environmentLook({ name: 'Choisie', color }, scheme).fill
  expect(picked('#FFD23F', 'light')).toBe(PRESETS.light.staging.fill)
  expect(derive('#ff5a36', 'light').fill).toBe(PRESETS.light.production.fill)
  for (const scheme of ['dark', 'light'] as const) for (const color of ['#FF9A3D', '#7ED957', '#FF8AD1']) expect(picked(color, scheme), scheme).toBe(color)
})
