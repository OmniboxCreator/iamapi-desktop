import en from '../../../locales/en.json'
import fr from '../../../locales/fr.json'
import type { Failure, Language } from './api'

export type Key = keyof typeof fr
export type Params = Record<string, string | number>
/** Textes qui varient avec un nombre : deux clés, `<clé>.one` et `<clé>.other`. */
type Countable = { [K in Key]: K extends `${infer Base}.one` ? Base : never }[Key]

const catalogs: Record<Language, Record<string, string>> = { fr, en }
const current = $state<{ language: Language }>({ language: 'fr' })

export const language = () => current.language

export function setLanguage(next: Language) {
  current.language = next
}

/** Écriture de droite à gauche, ou caractères qui retournent le sens de lecture : le reste de la phrase en serait mêlé. */
const TURNS = /[\u0590-\u08FF\u200E\u200F\u202A-\u202E\u2066-\u2069\uFB1D-\uFDFF\uFE70-\uFEFC]/
/** FSI et PDI d'Unicode : rien de ce qui est entre eux ne touche au reste. */
const [ISOLATE, RELEASE] = [0x2068, 0x2069].map((code) => String.fromCodePoint(code))
const isolated = (text: string) => (TURNS.test(text) ? `${ISOLATE}${text}${RELEASE}` : text)

/** Même règle que `core/src/i18n.rs`, bornes ci-dessus mises à part : `{nom}` se remplace, une accolade se double, une seule passe. */
export function fill(text: string, params: Params): string | null {
  let malformed = false
  const filled = text.replace(/\{\{|\}\}|\{([^}]*)\}|[{}]/g, (found, name?: string) => {
    if (found === '{{' || found === '}}') return found[0]!
    if (name !== undefined && Object.hasOwn(params, name)) return isolated(String(params[name]))
    malformed = true
    return ''
  })
  return malformed ? null : filled
}

export function t(key: Key, params: Params = {}): string {
  return fill(catalogs[current.language][key] ?? '', params) || key
}

export function plural(key: Countable, count: number, params: Params = {}): string {
  const form = new Intl.PluralRules(current.language).select(count) === 'one' ? 'one' : 'other'
  return t(`${key}.${form}` as Key, { count: number(count), ...params })
}

/** Les textes du cœur servent aussi à la commande, écrits au clavier : apostrophes droites, espaces ordinaires. */
const typeset = (text: string) => (current.language === 'fr' ? text.replace(/« /g, '«\u00a0').replace(/ (?=[»:;?!])/g, '\u00a0') : text).replace(/(?<=\p{L})'(?=\p{L})/gu, '’')

/** « Identifiant client » pour `clientId` : l'intitulé du champ à l'écran, que seul connaît ce catalogue. */
function fieldName(field: string): string {
  const key = Object.keys(catalogs.fr).find((other) => other === `ui.field.${field}` || (other.startsWith('ui.field.') && other.endsWith(`/${field}`)))
  return key ? t('ui.field.quoted', { name: t(key as Key) }) : field
}

/** Texte d'une erreur du cœur. Code inconnu ou texte mal formé : sa forme technique, jamais rien. */
export function failureText({ code, params }: Failure): string {
  // Le cœur date en temps universel ; l'utilisateur lit son heure.
  const at = Date.parse(params.date ?? '')
  const shown = { ...params, ...(!Number.isNaN(at) && { date: dateTime(at) }), ...(code === 'oauth.missing' && { field: fieldName(params.field ?? '') }) }
  const text = fill(typeset(catalogs[current.language][code] ?? ''), shown)
  return text || [code, ...Object.entries(params).map(([name, value]) => `${name}=${value}`)].join(' ')
}

export const hasText = (key: string): key is Key => key in catalogs.fr!

// ---- Nombres et dates, dans la langue de l'interface

export const number = (value: number, digits = 0) =>
  new Intl.NumberFormat(current.language, { maximumFractionDigits: digits }).format(value)

export function size(bytes: number): string {
  if (bytes < 1024) return t('ui.unit.bytes', { value: number(bytes) })
  if (bytes < 1024 ** 2) return t('ui.unit.kilobytes', { value: number(bytes / 1024, 1) })
  return t('ui.unit.megabytes', { value: number(bytes / 1024 ** 2, 1) })
}

export function duration(ms: number): string {
  if (ms < 1000) return t('ui.unit.milliseconds', { value: number(ms) })
  return t('ui.unit.seconds', { value: number(ms / 1000, 1) })
}

/** Sur 24 heures dans les deux langues : une mesure technique, et une colonne de largeur fixe. */
export const clock = (at: number) =>
  new Intl.DateTimeFormat(current.language, { hour: '2-digit', minute: '2-digit', hourCycle: 'h23' }).format(at)

export const list = (names: Array<string>) => new Intl.ListFormat(current.language).format(names)

const DAY_MS = 86_400_000
export const daysAgo = (at: number, now: number) =>
  new Intl.RelativeTimeFormat(current.language, { numeric: 'auto' }).format(Math.ceil((at - now) / DAY_MS), 'day')

/** « dans 3 heures » : l'unité la plus grande qui tienne au moins deux fois, jusqu'au jour. */
export function fromNow(at: number, now: number): string {
  const minutes = Math.round((at - now) / 60_000)
  const [value, unit] = Math.abs(minutes) < 120 ? ([minutes, 'minute'] as const) : Math.abs(minutes) < 2880 ? ([Math.round(minutes / 60), 'hour'] as const) : ([Math.round(minutes / 1440), 'day'] as const)
  return new Intl.RelativeTimeFormat(current.language).format(value, unit)
}

export const dateTime = (at: number) =>
  new Intl.DateTimeFormat(current.language, { dateStyle: 'long', timeStyle: 'short' }).format(at)
