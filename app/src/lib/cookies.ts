// Cookies d'un bocal : filtrer, grouper, lire une durée de vie. Fonctions pures ; aucune valeur n'y passe.

import type { Cookie, CookieKey, SameSite } from './api'
import { fromNow, t } from './i18n.svelte'
import { plain } from './tree'

export const cookieId = ({ domain, path, name }: CookieKey) => JSON.stringify([domain, path, name])

/** Domaine sans le point qui l'ouvre à ses sous-domaines. */
export const hostOfDomain = (domain: string) => domain.replace(/^\./, '')

/** `text` : un morceau du nom, du domaine ou du chemin, ou l'hôte entier d'un serveur, avec les cookies qu'il recevrait. */
export function matches({ key }: Cookie, text: string): boolean {
  const wanted = plain(text.trim())
  const isSentTo = key.domain.startsWith('.') && `.${wanted}`.endsWith(plain(key.domain))
  return isSentTo || [key.domain, key.name, key.path].some((part) => plain(part).includes(wanted))
}

export function bySite(cookies: Array<Cookie>): Array<{ domain: string; cookies: Array<Cookie> }> {
  const groups = Map.groupBy(cookies, (cookie) => cookie.key.domain)
  return [...groups].map(([domain, found]) => ({ domain, cookies: found }))
}

export const expiryText = (at: number | null, now: number) => (at === null ? t('ui.cookies.until_close') : at - now < 60_000 ? t('ui.cookies.soon') : fromNow(at, now))

// ---- Saisie. Une date écrite : le sélecteur du navigateur n'est pas le même, ou manque, d'un moteur à l'autre.

const two = (value: number) => String(value).padStart(2, '0')

export function toExpiry(at: number | null): string {
  if (at === null) return ''
  const date = new Date(at)
  return `${date.getFullYear()}-${two(date.getMonth() + 1)}-${two(date.getDate())} ${two(date.getHours())}:${two(date.getMinutes())}`
}

/** `null` : vide, donc jusqu'à la fermeture. `NaN` : illisible. */
export function readExpiry(text: string): number | null {
  const written = text.trim()
  if (!written) return null
  const [, ...parts] = written.match(/^(\d{4})-(\d\d)-(\d\d)(?:[ T](\d\d):(\d\d))?$/) ?? []
  const [year = NaN, month = NaN, day = NaN, hour = 0, minute = 0] = parts.map((part) => (part === undefined ? undefined : Number(part)))
  const at = new Date(year, month - 1, day, hour, minute).getTime()
  // Le 31 février devient sinon le 3 mars.
  return toExpiry(at).startsWith(written.replace('T', ' ')) ? at : NaN
}

export type Draft = { name: string; domain: string; hostOnly: boolean; path: string; expiry: string; secure: boolean; httpOnly: boolean; sameSite: SameSite | null }

export const toDraft = ({ key, expiresAt, hostOnly, secure, httpOnly, sameSite }: Cookie): Draft => ({
  name: key.name, domain: hostOfDomain(key.domain), hostOnly, path: key.path, expiry: toExpiry(expiresAt), secure, httpOnly, sameSite,
})

/** Champ que vise un refus `cookies.…` de Rust. */
export const FIELD_OF: Record<string, keyof Draft | 'value'> = {
  'cookies.name': 'name',
  'cookies.prefix': 'name',
  'cookies.value': 'value',
  'cookies.too_large': 'value',
  'cookies.missing': 'value',
  'cookies.domain': 'domain',
  'cookies.path': 'path',
  'cookies.same_site': 'sameSite',
}
