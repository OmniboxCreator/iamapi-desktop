// Bocaux du faux cœur. Les refus suivent `core::cookies`, sans la liste des suffixes publics.

import type { Commands } from '../index'
import type { CollectionId, Cookie, CookieKey } from '../types'
import type { Core } from './core'
import { failure } from './text'

type Kept = Cookie & { value: string }
const DAY = 86_400_000
const idOf = ({ domain, path, name }: CookieKey) => JSON.stringify([domain, path, name])

const cookie = (domain: string, name: string, value: string, more: Partial<Cookie> = {}): Kept => ({
  key: { domain, path: '/', name }, expiresAt: null, hostOnly: !domain.startsWith('.'), secure: true, httpOnly: false, sameSite: null, ...more, value,
})

const started = Date.now()
const received = (): Array<Kept> => [
  cookie('.boutique.example', 'langue', 'fr-FR', { expiresAt: started + 365 * DAY, sameSite: 'lax' }),
  cookie('.boutique.example', 'panier', 'p-90412-7f3a', { expiresAt: started + 3 * DAY, sameSite: 'lax' }),
  cookie('api.boutique.example', 'XSRF-TOKEN', '5b0c1d9e2f', { sameSite: 'strict' }),
  cookie('recette.boutique.example', 'session', '8c1f04d2a97b', { httpOnly: true, sameSite: 'strict', expiresAt: started + 40 * 60_000 }),
  cookie('recette.boutique.example', 'trace', 'oui', { key: { domain: 'recette.boutique.example', path: '/clients', name: 'trace' }, secure: false }),
  cookie('sso.boutique.example', '__Host-sso', 'sso-f1e2d3c4b5', { httpOnly: true, sameSite: 'none' }),
]

export class Jars {
  #jars: Map<CollectionId | null, Map<string, Kept>>

  /** `jar=<n>` : autant de cookies dans le bocal de la première collection. `jar=0` : aucun. */
  constructor(options: URLSearchParams) {
    const wanted = options.get('jar')
    const many = Array.from({ length: Number(wanted) }, (_, i) => cookie(`service-${i % 40}.boutique.example`, `cookie_${i}`, `valeur-${i}`))
    this.#jars = new Map([['boutique', new Map((wanted === null ? received() : many).map((kept) => [idOf(kept.key), kept]))]])
  }

  of(collection: CollectionId | null): Map<string, Kept> {
    const jar = this.#jars.get(collection) ?? new Map<string, Kept>()
    this.#jars.set(collection, jar)
    for (const [id, { expiresAt }] of jar) if (expiresAt !== null && expiresAt <= Date.now()) jar.delete(id)
    return jar
  }

  /** Celui que pose chaque réponse du faux serveur. */
  receive(collection: CollectionId | null, host: string) {
    const kept = cookie(host.replace(/:\d+$/, ''), 'session', '8c1f04d2a97b', { httpOnly: true })
    this.of(collection).set(idOf(kept.key), kept)
  }

  save(collection: CollectionId | null, { value, ...given }: Cookie, replaces: CookieKey | null) {
    const jar = this.of(collection)
    const own = given.key.domain.replace(/^\./, '').toLowerCase()
    const key = { ...given.key, domain: given.hostOnly ? own : `.${own}` }
    const old = jar.get(idOf(replaces ?? key))
    const next = value ?? old?.value
    if (next === undefined) throw failure('cookies.missing')
    if (/[;\r\n]/.test(next) || next.trim() !== next) throw failure('cookies.value')
    if (/[=;\s]/.test(key.name) || (!key.name && !next)) throw failure('cookies.name')
    if (!/^[^\s/:;]+$/.test(own) || (!given.hostOnly && !own.includes('.'))) throw failure('cookies.domain')
    if (!key.path.startsWith('/') || key.path.includes(';')) throw failure('cookies.path')
    if (/^__Host-/i.test(key.name) && !(given.secure && given.hostOnly && key.path === '/')) throw failure('cookies.prefix', { prefix: '__Host-' })
    if (given.sameSite === 'none' && !given.secure) throw failure('cookies.same_site')
    if (old) jar.delete(idOf(old.key))
    jar.set(idOf(key), { ...given, key, value: next })
  }
}

/** Rangés comme par Rust : par domaine, sous-domaines compris ou non, puis chemin et nom. */
const rank = ({ key }: Cookie) => [key.domain.replace(/^\./, ''), key.domain, key.path, key.name].join('\n')

export const cookieCommands = ({ jars }: Core) =>
  ({
    async cookiesList({ collection }) {
      const listed = [...jars.of(collection).values()].map((kept): Cookie => ({ ...kept, value: null }))
      return listed.sort((a, b) => (rank(a) < rank(b) ? -1 : 1))
    },
    async cookieReveal({ collection, key }) {
      const kept = jars.of(collection).get(idOf(key))
      if (!kept) throw failure('cookies.missing')
      return kept.value
    },
    cookieSave: async ({ collection, cookie: given, replaces }) => jars.save(collection, given, replaces),
    async cookiesDelete({ collection, keys }) {
      for (const key of keys) jars.of(collection).delete(idOf(key))
    },
  }) satisfies Partial<Commands>
