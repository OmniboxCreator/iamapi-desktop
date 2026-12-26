// Couleur vive de l'interface : celle de l'environnement actif (maquette, « La seule couleur vive »).
//
// Trois environnements courants gardent les teintes exactes de la maquette. Toute autre couleur, choisie par
// l'utilisateur ou attribuée d'après le nom, donne les cinq mêmes teintes par calcul, avec les contrastes exigés.

import type { Environment } from './api'

export type Scheme = 'dark' | 'light'
export type EnvironmentIcon = 'local' | 'staging' | 'production' | 'server' | 'none'
export type Look = {
  icon: EnvironmentIcon
  /** Aplat, texte sur cet aplat, texte de couleur, trait de couleur, fond teinté. */
  fill: string
  ink: string
  text: string
  line: string
  tint: string
}

const look = (icon: EnvironmentIcon, [fill, ink, text, line, tint]: [string, string, string, string, string]): Look => ({
  icon,
  fill,
  ink,
  text,
  line,
  tint,
})

export const PRESETS: Record<Scheme, Record<'local' | 'staging' | 'production' | 'none', Look>> = {
  dark: {
    local: look('local', ['#45D9F2', '#03222A', '#5FE0F5', '#45D9F2', '#0F3540']),
    staging: look('staging', ['#FFD23F', '#241A00', '#FFD65A', '#FFD23F', '#2D2C16']),
    production: look('production', ['#FF5A36', '#1C0500', '#FF9478', '#FF5A36', '#3B1912']),
    none: look('none', ['#9CCFC9', '#0B1719', '#B2DAD5', '#9CCFC9', '#1F3A3C']),
  },
  light: {
    local: look('local', ['#006F8C', '#FFFFFF', '#005F7D', '#006F8C', '#CFEAF1']),
    staging: look('staging', ['#FFCB2B', '#2B1F00', '#6F4B00', '#946700', '#FBEDC2']),
    production: look('production', ['#C4270E', '#FFFFFF', '#A01E09', '#C4270E', '#FBDDD6']),
    none: look('none', ['#2F6663', '#FFFFFF', '#285754', '#2F6663', '#D3E5E2']),
  },
}

/** Couleurs du fichier que la maquette a déjà déclinées pour les deux thèmes. */
const DRAWN: Record<string, 'local' | 'staging' | 'production'> = { '#45D9F2': 'local', '#FFD23F': 'staging', '#FF5A36': 'production' }

/** Surfaces extrêmes de chaque thème (`--bg0` à `--bg4`) : ce qui se lit sur les deux se lit entre elles. */
const SURFACES: Record<Scheme, [string, string]> = { dark: ['#070F11', '#1D373C'], light: ['#D3E0DF', '#FCFEFD'] }
/** Pour un environnement sans couleur ni nom connu. Sans rouge : il dirait « production » à tort. */
const FALLBACKS = ['#A98BFF', '#7ED957', '#FF8AD1', '#5B9BFF', '#C9D64F', '#3FD0A4']

type Rgb = [number, number, number]
const parse = (hex: string) => [1, 3, 5].map((i) => parseInt(hex.slice(i, i + 2), 16)) as Rgb
const format = (rgb: Rgb) => `#${rgb.map((c) => Math.round(c).toString(16).padStart(2, '0')).join('')}`.toUpperCase()
export const mix = (a: string, b: string, share: number) => {
  const [from, to] = [parse(a), parse(b)]
  return format(from.map((c, i) => c + (to[i]! - c) * share) as Rgb)
}

function luminance(hex: string): number {
  const [r, g, b] = parse(hex).map((c) => {
    const s = c / 255
    return s <= 0.04045 ? s / 12.92 : ((s + 0.055) / 1.055) ** 2.4
  }) as Rgb
  return 0.2126 * r + 0.7152 * g + 0.0722 * b
}

/** Rapport de contraste WCAG, de 1 à 21. */
export function contrast(a: string, b: string): number {
  const [light, dark] = [luminance(a), luminance(b)].sort((x, y) => y - x) as [number, number]
  return (light + 0.05) / (dark + 0.05)
}

/** Rapproche `color` de `end` jusqu'au contraste voulu sur chaque fond. */
function readable(color: string, end: string, ratio: number, backgrounds: Array<string>): string {
  for (let share = 0; share < 1; share += 0.05) {
    const candidate = mix(color, end, share)
    if (backgrounds.every((background) => contrast(candidate, background) >= ratio)) return candidate
  }
  return end
}

/** L'aplat est la couleur choisie, telle quelle : ce qui se lit dessus, autour ou à côté s'y adapte. */
export function derive(color: string, scheme: Scheme): Look {
  const drawn = DRAWN[color.toUpperCase()]
  if (drawn) return { ...PRESETS[scheme][drawn], icon: 'server' }
  const surfaces = SURFACES[scheme]
  const [away, near] = scheme === 'dark' ? ['#FFFFFF', surfaces[0]] : ['#000000', surfaces[1]]
  const tint = mix(near, color, 0.18)
  const inks = [mix(color, '#000000', 0.88), '#FFFFFF', '#000000']
  return {
    icon: 'server',
    fill: color.toUpperCase(),
    ink: inks.find((ink) => contrast(ink, color) >= 4.5) ?? '#000000',
    text: readable(color, away, 4.5, [...surfaces, tint]),
    line: readable(color, away, 3, [...surfaces, tint]),
    tint,
  }
}

/** Avant « production », car « préproduction » le contient. */
const KINDS: Array<[RegExp, 'local' | 'staging' | 'production']> = [
  [/pr[ée][-_ ]?prod|recette|staging|\b(test|qa|uat|int[ée]gration)\b/i, 'staging'],
  [/prod/i, 'production'],
  [/local|\bdev/i, 'local'],
]

/** Apparence d'un environnement. Sans couleur choisie, elle ne dépend que de son nom : la même pour toute l'équipe. */
export function environmentLook(environment: Pick<Environment, 'name' | 'color'> | null, scheme: Scheme): Look {
  if (!environment) return PRESETS[scheme].none
  const kind = KINDS.find(([pattern]) => pattern.test(environment.name))?.[1]
  const preset = kind && PRESETS[scheme][kind]
  if (environment.color && /^#[0-9a-f]{6}$/i.test(environment.color)) {
    return { ...derive(environment.color, scheme), icon: preset?.icon ?? 'server' }
  }
  if (preset) return preset
  const hash = [...environment.name.toLowerCase()].reduce((sum, c) => (sum * 31 + c.codePointAt(0)!) >>> 0, 7)
  return derive(FALLBACKS[hash % FALLBACKS.length]!, scheme)
}

/** Pose les teintes sur un élément et ce qu'il contient. Par le CSSOM : la CSP refuse tout attribut `style`. */
export const paint = (look: Look) => (node: HTMLElement) => {
  node.style.setProperty('--env', look.fill)
  node.style.setProperty('--env-ink', look.ink)
  node.style.setProperty('--env-text', look.text)
  node.style.setProperty('--env-line', look.line)
  node.style.setProperty('--env-tint', look.tint)
}
