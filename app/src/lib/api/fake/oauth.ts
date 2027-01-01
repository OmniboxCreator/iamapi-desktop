// OAuth 2.0 du faux cœur : un jeton par collection, environnement et configuration, et un navigateur qui répond tout seul.
//   ?browser=never      le navigateur ne s'ouvre pas : la demande attend
//   ?oauth=<code>       le serveur refuse : `oauth.refused`, `oauth.timeout`, `oauth.status`…
//   ?expires=<ms>       durée des jetons ; 0 : le serveur ne la dit pas

import type { Commands, OAuth2 } from '../index'
import type { SendId, Token, Write } from '../types'
import type { Core } from './core'
import type { Open } from './documents'
import { chainOf, scopesOf } from './lineage'
import { effectiveAuth } from './preview'
import { MASK } from '../../template'
import { failure } from './text'

const sleep = (ms: number) => new Promise<void>((done) => setTimeout(done, ms))
const REASONS: Record<string, Record<string, string>> = { 'oauth.refused': { reason: 'access_denied' }, 'oauth.timeout': { seconds: '300' }, 'oauth.status': { status: '404' }, 'oauth.port': { port: '8990' } }

export class Tokens {
  #core: Core
  /** Échéance de chaque jeton, `null` si le serveur ne l'a pas dite. */
  #held = new Map<string, number | null>()
  /** Adresses ouvertes dans le navigateur, par demande. */
  readonly opened = new Map<SendId, string>()

  constructor(core: Core) {
    this.#core = core
  }

  /** Configuration qui s'applique à ce document, ses variables remplacées. `null` : ce n'est pas de l'OAuth 2.0. */
  #config(open: Open): { config: OAuth2; key: string; place: string | null } | null {
    const found = effectiveAuth(chainOf(this.#core.world, open))
    if (found?.auth.type !== 'oauth2') return null
    const scopes = scopesOf(this.#core.world, open)
    const written = JSON.stringify(found.auth)
    const config = JSON.parse(scopes.render(written)) as OAuth2
    if ([...scopes.missing.values()].some((missing) => missing.secret)) this.#core.world.needVault(open.collection)
    const names = [...scopes.missing.keys()]
    if (names.length) throw failure('request.missing_variables', { names: names.join(', ') })
    const { tokenConfig: _place, settings: _settings, state: _state, ...decisive } = config
    const place = found.origin.path !== null ? null : open.kind === 'request' ? '/http/auth' : '/request/auth'
    return { config, place, key: JSON.stringify([open.collection?.id, open.collection?.environment, decisive]) }
  }

  read(open: Open): Token {
    const writes = this.#asking(open)
    let key: string | undefined
    try {
      key = this.#config(open)?.key
    } catch {
      // Une variable manque : aucun jeton n'a pu être demandé.
    }
    const until = key === undefined ? undefined : this.#held.get(key)
    if (until === undefined) return { state: 'none', expiresAt: null, writes }
    return { state: until !== null && until <= Date.now() ? 'expired' : 'valid', expiresAt: until, writes }
  }

  /** Ce qu'une demande de jeton écrit. Le parcours implicite n'emploie que le navigateur. */
  #asking(open: Open): Array<Write> {
    const auth = effectiveAuth(chainOf(this.#core.world, open))?.auth as OAuth2 | undefined
    if (auth?.type !== 'oauth2' || auth.flow === 'implicit' || !auth.accessTokenUrl) return []
    return [{ method: 'POST', address: scopesOf(this.#core.world, open).render(String(auth.accessTokenUrl), MASK) }]
  }

  /** La même, si l'envoi doit la faire. */
  needed(open: Open): Array<Write> {
    const auth = effectiveAuth(chainOf(this.#core.world, open))?.auth as OAuth2 | undefined
    return auth?.settings?.autoFetchToken === false || this.read(open).state === 'valid' ? [] : this.#asking(open)
  }

  forget(open: Open) {
    const found = this.#config(open)
    if (found) this.#held.delete(found.key)
  }

  /** Avant un envoi : rien si un jeton est encore bon. */
  async need(open: Open, send: SendId, start: number) {
    const found = effectiveAuth(chainOf(this.#core.world, open))
    const { state } = this.read(open)
    if (found?.auth.type !== 'oauth2' || state === 'valid') return
    const { settings, refreshTokenUrl } = found.auth as OAuth2
    let refused = failure('oauth.token_needed')
    if (state === 'expired' && settings?.autoRefreshToken === true) {
      const { key, place } = this.#config(open)!
      if (!refreshTokenUrl || /^(https?:|\{\{)/.test(String(refreshTokenUrl))) {
        await sleep(120 / this.#core.speed)
        return this.#give(key)
      }
      refused = failure('oauth.url_scheme', {}, place && `${place}/refreshTokenUrl`)
    }
    // Comme Rust : un renouvellement refusé fait redemander un jeton, si la configuration le permet.
    if (settings?.autoFetchToken === false) throw refused
    await this.fetch(open, send, start)
  }

  async fetch(open: Open, send: SendId, start: number): Promise<Token> {
    const found = this.#config(open)
    if (!found) throw failure('request.auth_unsupported', { kind: 'oauth2' })
    const { config, key, place } = found
    check(config, place)
    if (config.flow === 'authorization_code' || config.flow === 'implicit') await this.#browse(config, send, start)
    this.#core.world.emit({ type: 'sendProgress', send, phase: 'token', at: Date.now() - start })
    await sleep(120 / this.#core.speed)
    const code = this.#core.options.get('oauth')
    if (code) throw failure(code, REASONS[code] ?? {}, place && code === 'oauth.port' ? `${place}/callbackUrl` : null)
    this.#give(key)
    return this.read(open)
  }

  #give(key: string) {
    const life = Number(this.#core.options.get('expires') ?? 3_600_000)
    this.#held.set(key, life ? Date.now() + life : null)
  }

  async #browse({ authorizationUrl, credentials, pkce }: OAuth2, send: SendId, start: number) {
    const proof = pkce?.disabled ? '' : `&code_challenge=9f2c&code_challenge_method=${pkce?.method ?? 'S256'}`
    this.opened.set(send, `${authorizationUrl}?response_type=code&client_id=${credentials?.clientId}&state=4b1d${proof}`)
    this.#core.world.emit({ type: 'sendProgress', send, phase: 'authorize', at: Date.now() - start })
    try {
      await (this.#core.options.get('browser') === 'never' ? new Promise(() => {}) : sleep(900 / this.#core.speed))
    } finally {
      this.opened.delete(send)
    }
  }
}

/** Mêmes refus que `core::oauth`, avant de contacter quiconque. */
function check(config: OAuth2, place: string | null) {
  const refuse = (code: string, field: string, params = {}) => {
    throw failure(code, params, place && `${place}/${field}`)
  }
  const { flow, authorizationUrl, accessTokenUrl, credentials, resourceOwner, callbackUrl } = config
  const isBrowsed = flow === 'authorization_code' || flow === 'implicit'
  const needed: Array<[string, unknown]> = [
    ...(isBrowsed ? [['authorizationUrl', authorizationUrl] as [string, unknown]] : []),
    ...(flow === 'implicit' ? [] : [['accessTokenUrl', accessTokenUrl] as [string, unknown]]),
    ['credentials/clientId', credentials?.clientId],
    ...(flow === 'resource_owner_password_credentials' ? [['resourceOwner/username', resourceOwner?.username], ['resourceOwner/password', resourceOwner?.password]] as Array<[string, unknown]> : []),
  ]
  for (const [field, value] of needed) {
    if (!String(value ?? '').trim()) refuse('oauth.missing', field, { field: field.split('/').at(-1)! })
    if (field.endsWith('Url') && !/^https?:\/\/[^/@]+(\/[^@]*)?$/.test(String(value))) refuse('oauth.url_scheme', field)
  }
  if (isBrowsed && callbackUrl && !/^http:\/\/(127\.0\.0\.1|\[::1\]|localhost)(:\d+)?(\/[^#]*)?$/.test(String(callbackUrl).trim())) refuse('oauth.callback_url', 'callbackUrl')
}

/** Comme Rust : ce que l'utilisateur n'a pas accepté ne part pas vers un environnement protégé. */
export function refuseUnconfirmed({ collection }: Open, writes: Array<Write>, confirmed: Array<Write>) {
  const isAccepted = ({ method, address }: Write) => confirmed.some((other) => other.method === method && other.address === address)
  if (!collection?.environment || !collection.protected.has(collection.environment) || writes.every(isAccepted)) return
  throw failure(confirmed.length ? 'ui.doc_stale' : 'ui.environment_protected')
}

export const tokenCommands = (core: Core) =>
  ({
    tokenRead: async ({ doc }) => core.tokens.read(core.world.document(doc)),
    async tokenFetch({ doc, revision, environment, send, confirmed }) {
      if (core.cancelled.delete(send)) throw failure('ui.cancelled')
      const open = core.world.document(doc)
      core.world.check(open, revision)
      if ((open.collection?.environment ?? null) !== environment) throw failure('ui.environment_changed')
      refuseUnconfirmed(open, core.tokens.read(open).writes, confirmed)
      const token = await core.cancellable(send, core.tokens.fetch(open, send, Date.now()))
      core.world.emit({ type: 'variablesChanged', collection: open.collection?.id ?? '' })
      return token
    },
    async tokenForget({ doc }) {
      const open = core.world.document(doc)
      core.tokens.forget(open)
      core.world.emit({ type: 'variablesChanged', collection: open.collection?.id ?? '' })
    },
    async authorizationCopy({ send }) {
      const address = core.tokens.opened.get(send)
      if (!address) throw failure('ui.cancelled')
      await navigator.clipboard.writeText(address)
    },
  }) satisfies Partial<Commands>

