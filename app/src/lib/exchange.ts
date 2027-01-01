// Lecture d'un envoi : phases, étapes franchies, points à signaler.

import type { Exchange, Failure, Phase, Timings } from './api'
import { dateTime, daysAgo, failureText, type Key, plural, t } from './i18n.svelte'
import type { Step } from './state/sends.svelte'

export const PHASES = ['dns', 'connect', 'proxy', 'tls', 'send', 'wait', 'download'] as const satisfies Array<Phase>
export const phaseName = (phase: Phase) => t(`ui.phase.${phase}` as Key)

/** Serveur d'une adresse réelle, port compris. */
export const hostOf = (address: string) => address.replace(/^\w+:\/\//, '').split(/[/?#]/)[0] ?? ''

export type Lap = { phase: (typeof PHASES)[number]; start: number; ms: number }

/** Phases qui ont eu lieu, bout à bout. */
export function laps(timings: Timings): Array<Lap> {
  let start = 0
  return PHASES.flatMap((phase) => {
    const ms = timings[phase]
    if (ms === null) return []
    const lap = { phase, start, ms }
    start += ms
    return [lap]
  })
}

/** Graduations rondes d'une chronologie : entre 3 et 7. */
export function ticks(total: number): Array<number> {
  const rough = Math.max(1, total) / 5
  const power = 10 ** Math.floor(Math.log10(rough))
  const step = [1, 2, 5, 10].map((factor) => factor * power).find((candidate) => candidate >= rough)!
  return Array.from({ length: Math.floor(total / step) + 1 }, (_, i) => i * step)
}

export type Stage = { phase: Phase; state: 'done' | 'broken' | 'pending'; ms: number | null }

/** Étapes d'un envoi sans réponse : franchies, celle qui a échoué, et la suivante. */
export function stages(steps: Array<Step>): Array<Stage> {
  const done = steps.map(({ phase, at }, i): Stage => {
    const next = steps[i + 1]
    return { phase, state: next ? 'done' : 'broken', ms: next ? next.at - at : null }
  })
  const last = done.at(-1)?.phase
  const isBeforeSend = last !== undefined && !['send', 'wait', 'download'].includes(last)
  return isBeforeSend ? [...done, { phase: 'send', state: 'pending', ms: null }] : done
}

/** Rien n'est parti : ni en-tête ni corps. */
export const isUnsent = (steps: Array<Step>) => !steps.some(({ phase }) => phase === 'send')

/** Ce qu'il faut dire à côté du statut, avertissements compris. */
export function remarks(exchange: Exchange): Array<string> {
  const { tls, endUnconfirmed, discarded, redirects, proxySetAside, scriptSkipped, login, proxyLogin, certificateUnasked } = exchange
  const removed = [...new Set(redirects.flatMap((redirect) => redirect.removed))]
  return [
    ...(tls?.ignored ? [t('ui.remark.unverified', { reason: failureText(tls.ignored) })] : []),
    ...(login?.isFallback || proxyLogin?.isFallback ? [t('ui.remark.login_fallback')] : []),
    ...(certificateUnasked ? [failureText(certificateUnasked)] : []),
    ...(endUnconfirmed ? [t('ui.remark.maybe_cut')] : []),
    ...(discarded ? [plural('ui.remark.discarded', discarded)] : []),
    ...(redirects.length ? [plural('ui.remark.redirects', redirects.length)] : []),
    ...(removed.length ? [t('ui.remark.removed', { names: removed.join(', ') })] : []),
    ...(proxySetAside ? [t('ui.remark.proxy_set_aside')] : []),
    ...(scriptSkipped ? [t('ui.remark.script_skipped', { reason: failureText(scriptSkipped) })] : []),
  ]
}

/** Titres et dates d'un certificat hors de ses dates : le cas le plus courant mérite mieux que le texte du code. */
export function headline({ code, params }: Failure, now: number): { status: string; title: string; facts: Array<[string, string]> } | null {
  const isExpired = code === 'net.tls_expired'
  const at = Date.parse(params.date ?? '')
  if ((!isExpired && code !== 'net.tls_not_yet_valid') || Number.isNaN(at)) return null
  const host = params.host ?? ''
  const issuer: Array<[string, string]> = params.issuer ? [[t('ui.failure.issuer'), params.issuer]] : []
  return isExpired
    ? { status: t('ui.failure.expired'), title: t('ui.failure.expired_title', { host, when: daysAgo(at, now) }), facts: [[t('ui.failure.valid_until'), dateTime(at)], ...issuer] }
    : { status: t('ui.failure.early'), title: t('ui.failure.early_title', { host }), facts: [[t('ui.failure.valid_from'), dateTime(at)], ...issuer] }
}

/** Première phrase d'un message, puis le reste. Un chemin seul (`Clients/folder.yml : …`) n'est pas un titre. */
export function split(text: string): [title: string, rest: string] {
  const first = text.search(/[.:] /)
  const isPath = first >= 0 && !/\s/.test(text.slice(0, first).trim())
  const next = isPath ? text.slice(first + 1).search(/\. /) : -1
  const end = isPath ? (next < 0 ? -1 : first + 1 + next) : first
  if (end < 0) return [text, '']
  const rest = text.slice(end + 2)
  return [text.slice(0, end + 1).replace(/\s*:$/, '.'), rest.charAt(0).toUpperCase() + rest.slice(1)]
}

// ---- « Que faire »

export type Remedy = 'copy' | 'retry' | 'insecure' | 'http' | 'https' | 'token' | 'auth' | 'source' | 'file' | 'body' | 'headers' | 'proxy' | 'cookies' | 'settings' | 'certificates' | 'collection'
/** `remedy` : `null` si rien, dans cette fenêtre, ne peut le faire. */
type Advice = { remedy: Remedy | null; title: Key; text: Key }

const RETRY: Advice = { remedy: 'retry', title: 'ui.advice.retry', text: 'ui.advice.retry_text' }
const CERTIFICATE: Array<Advice> = [
  { remedy: 'copy', title: 'ui.advice.certificate', text: 'ui.advice.certificate_text' },
  { remedy: 'insecure', title: 'ui.advice.insecure', text: 'ui.advice.insecure_text' },
]
const SECRETS: Advice = { remedy: 'retry', title: 'ui.advice.secrets', text: 'ui.advice.secrets_text' }
const CLOCK: Advice = { remedy: 'retry', title: 'ui.advice.clock', text: 'ui.advice.clock_text' }

const SETUP: Advice = { remedy: 'auth', title: 'ui.advice.oauth', text: 'ui.advice.oauth_text' }
const TOKEN: Advice = { remedy: 'token', title: 'ui.advice.token', text: 'ui.advice.token_text' }
const PATH: Advice = { remedy: 'body', title: 'ui.advice.file', text: 'ui.advice.file_text' }
const FILES: Record<string, Array<Advice>> = {
  'request.file_outside': [{ remedy: 'file', title: 'ui.advice.allow_file', text: 'ui.advice.allow_file_text' }, PATH],
  'request.certificate_outside': [{ remedy: 'file', title: 'ui.advice.allow_file', text: 'ui.advice.allow_certificate_text' }],
  'request.file_data': [{ ...PATH, text: 'ui.advice.data_file_text' }],
  'request.file_missing': [PATH],
  'request.file_kind': [PATH],
}
const COOKIES: Array<Advice> = [
  { remedy: 'cookies', title: 'ui.advice.cookies', text: 'ui.advice.cookies_text' },
  { remedy: 'headers', title: 'ui.advice.cookie_header', text: 'ui.advice.cookie_header_text' },
]
const INHERITED: Array<Advice> = [
  { remedy: 'source', title: 'ui.advice.auth_source', text: 'ui.advice.auth_source_text' },
  { remedy: 'auth', title: 'ui.advice.auth_own', text: 'ui.advice.auth_own_text' },
]

/**
 * Un accord porte sur ce que l'utilisateur lit. Rust donne l'hôte tel qu'il sera joint, en ASCII : autre chose est masqué, ou
 * trompe l'œil (lettre d'un autre alphabet, sens de lecture retourné).
 */
export const isReadableProxy = (address: string) => /^[!-~]+$/.test(address)
const proxyAdvice = (proxy = ''): Array<Advice> => [
  !isReadableProxy(proxy) ? { remedy: null, title: 'ui.advice.proxy_masked', text: 'ui.advice.proxy_masked_text' } : { remedy: 'proxy', title: 'ui.advice.proxy', text: 'ui.advice.proxy_text' },
]

/** Les réglages d'IamApi ne changent rien au proxy que la collection écrit elle-même. */
const OWNER: Advice = { remedy: 'collection', title: 'ui.advice.proxy_owner', text: 'ui.advice.proxy_owner_text' }
const brokenProxy = (isFromCollection: boolean): Array<Advice> => [
  isFromCollection ? OWNER : { remedy: 'settings', title: 'ui.advice.proxy_settings', text: 'ui.advice.proxy_settings_text' },
  { remedy: 'retry', title: 'ui.advice.proxy_retry', text: 'ui.advice.proxy_retry_text' },
]

/** Gestes proposés pour un code. Sans entrée, le texte de l'erreur suffit. */
export function advice({ code, params }: Failure, isCollectionProxy = false): Array<Advice> {
  if (code.startsWith('net.proxy_') || code === 'net.unrouted') return brokenProxy(isCollectionProxy)
  if (code.startsWith('request.proxy_')) return [OWNER]
  if (code === 'request.certificate_file') return [{ remedy: 'collection', title: 'ui.advice.certificates', text: 'ui.advice.certificates_text' }]
  if (code === 'ui.proxy_unconfirmed') return proxyAdvice(params.proxy)
  if (/^net\.(tls_client_refused|certificate_|key_|passphrase_|not_authority)/.test(code)) return [{ remedy: 'certificates', title: 'ui.advice.certificates', text: 'ui.advice.certificates_text' }]
  // Ce qui peut passer au nouvel essai : un ticket renouvelé, un contrôleur de domaine revenu.
  if (/^login\.(ticket_|timeout|domain|clock|closed)/.test(code)) return [RETRY]
  if (code === 'request.auth_unsupported_inherited') return INHERITED
  if (code === 'net.cookies_unsent' || code === 'net.cookies_size') return COOKIES
  if (['oauth.timeout', 'oauth.refused', 'oauth.token_needed'].includes(code)) return [TOKEN, SETUP]
  if (code.startsWith('oauth.')) return [SETUP]
  if (FILES[code]) return FILES[code]
  if (code === 'net.tls_expired' || code === 'net.tls_not_yet_valid') return [CERTIFICATE[0]!, CLOCK, CERTIFICATE[1]!]
  if (['net.tls_wrong_name', 'net.tls_no_name', 'net.tls_self_signed', 'net.tls_own_authority', 'net.tls_unknown_issuer'].includes(code)) return CERTIFICATE
  if (code === 'net.tls_absent') return [{ remedy: 'http', title: 'ui.advice.http', text: 'ui.advice.http_text' }]
  if (code === 'net.tls_expected') return [{ remedy: 'https', title: 'ui.advice.https', text: 'ui.advice.https_text' }]
  if (/^net\.(timeout_|dns|refused|unreachable|closed)/.test(code)) return [{ ...RETRY, text: code === 'net.dns' ? 'ui.advice.dns_text' : RETRY.text }]
  // Renvoyer repose la question que l'utilisateur vient de refermer.
  if (['secrets.passphrase_required', 'secrets.no_key', 'secrets.keyring', 'secrets.copy'].includes(code)) return [SECRETS]
  return []
}
