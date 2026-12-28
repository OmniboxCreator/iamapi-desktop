// Réglages de l'application : ce qui se tape, ce qui s'écrit, et le champ de ce qui ne va pas. Fonctions pures.

import type { CertificateAuthority, CertificateSetting, ProxyAuth, ProxyMode, ProxyProtocol, Settings } from './api'
import type { Key } from './i18n.svelte'

export type Section = 'look' | 'sending' | 'proxy' | 'certificates' | 'about'
export type Field = 'globalVariables' | 'timeout' | 'maxRedirects' | 'mode' | 'host' | 'port' | 'username' | 'script' | 'certificates'

/** Les réglages d'envoi, tels que les champs les montrent. */
export type Form = {
  globalVariables: string
  timeout: string
  followRedirects: boolean
  maxRedirects: string
  verifyTls: boolean
  mode: ProxyMode
  protocol: ProxyProtocol
  method: ProxyAuth
  host: string
  port: string
  username: string
  bypass: string
  script: string
  authority: CertificateAuthority | null
  certificates: Array<CertificateSetting>
}

/** Ce qui manque à un certificat pour être présenté. */
export const isIncomplete = (one: CertificateSetting) => !one.domain.trim() || !one.certificatePath

export const PROTOCOLS: Array<{ id: ProxyProtocol; label: string }> = [
  { id: 'http', label: 'HTTP' },
  { id: 'https', label: 'HTTPS' },
  { id: 'socks4', label: 'SOCKS4' },
  { id: 'socks5', label: 'SOCKS5' },
]
export const PROXY_AUTHS: Array<{ id: ProxyAuth; label: string }> = [
  { id: 'basic', label: 'Basic' },
  { id: 'digest', label: 'Digest' },
  { id: 'ntlm', label: 'NTLM' },
  { id: 'negotiate', label: 'Negotiate (Kerberos)' },
]
/** Employé quand le port reste vide (`core::request`). */
export const USUAL_PORT: Record<ProxyProtocol, number> = { http: 80, https: 443, socks4: 1080, socks5: 1080 }

export const toForm = ({ globalVariables, timeoutMs, followRedirects, maxRedirects, verifyTls, proxy, certificateAuthority, clientCertificates }: Settings): Form => ({
  authority: certificateAuthority && { ...certificateAuthority },
  certificates: clientCertificates.map((one) => ({ ...one })),
  globalVariables,
  timeout: String(timeoutMs),
  followRedirects,
  maxRedirects: String(maxRedirects),
  verifyTls,
  mode: proxy.mode,
  protocol: proxy.protocol,
  method: proxy.method,
  host: proxy.host,
  port: proxy.port === null ? '' : String(proxy.port),
  username: proxy.username,
  bypass: proxy.bypass.join(', '),
  script: proxy.script,
})

/** Rust les garde sur 32 bits. */
const LARGEST = 2 ** 32 - 1
/** `null` : pas un nombre entier entre ces bornes. */
function whole(text: string, min: number, max: number): number | null {
  const value = /^\d+$/.test(text.trim()) ? Number(text) : NaN
  return value >= min && value <= max ? value : null
}

const IPV6 = /^(?:\[[\da-f:.]+\]|[\da-f.]*:[\da-f.]*:[\da-f:.]*)$/i
const isHost = (text: string) => IPV6.test(text) || /^[^\s/@:[\]]+$/.test(text)

/** Adresse sans compte, ou chemin entier : depuis quel dossier partirait un chemin relatif ? */
const isScript = (text: string) => /^(?:https?:\/\/[^\s/?#@]+(?:[/?#]\S*)?|file:\/\/\S+)$/i.test(text) || /^(?:\/|[a-z]:[\\/]|\\\\)[^\n]+$/i.test(text)

function validGlobals(text: string): boolean {
  if (!text) return true
  if (new TextEncoder().encode(text).length > 1 << 20) return false
  try {
    const value = JSON.parse(text)
    return value !== null && typeof value === 'object' && !Array.isArray(value) &&
      Object.keys(value).every((key) => /^[a-zA-Z0-9._-]+$/.test(key) && key !== 'process.env' && !key.startsWith('process.env.'))
  } catch {
    return false
  }
}

/** `change` : ce qui se lit ; un champ refusé y garde sa valeur d'avant, et `problems` dit pourquoi. */
export function readForm(form: Form, before: Settings): { change: Pick<Settings, 'globalVariables' | 'timeoutMs' | 'followRedirects' | 'maxRedirects' | 'verifyTls' | 'proxy' | 'certificateAuthority' | 'clientCertificates'>; problems: Partial<Record<Field, Key>> } {
  const globals = form.globalVariables.trim()
  const valid = validGlobals(globals)
  const timeoutMs = whole(form.timeout, 0, LARGEST)
  const maxRedirects = whole(form.maxRedirects, 0, LARGEST)
  const isManual = form.mode === 'manual'
  const [host, isUsual] = [form.host.trim(), form.port.trim() === '']
  const port = isUsual ? null : whole(form.port, 1, 65_535)
  const isPortWrong = !isUsual && port === null
  const script = form.script.trim()
  return {
    change: {
      globalVariables: valid ? globals : before.globalVariables,
      timeoutMs: timeoutMs ?? before.timeoutMs,
      followRedirects: form.followRedirects,
      maxRedirects: maxRedirects ?? before.maxRedirects,
      verifyTls: form.verifyTls,
      certificateAuthority: form.authority,
      clientCertificates: form.certificates.map((one) => ({ ...one, domain: one.domain.trim() })),
      proxy: {
        mode: form.mode,
        protocol: form.protocol,
        method: form.method,
        host,
        port: isPortWrong ? before.proxy.port : port,
        username: form.username.trim(),
        hasPassword: before.proxy.hasPassword,
        bypass: form.bypass.split(/[\s,;]+/).filter(Boolean),
        script,
      },
    },
    problems: {
      ...(!valid && { globalVariables: 'ui.settings.globals_invalid' as const }),
      ...(form.certificates.some(isIncomplete) && { certificates: 'ui.settings.certificate_incomplete' as const }),
      ...(timeoutMs === null && { timeout: 'ui.settings.not_whole' as const }),
      ...(maxRedirects === null && { maxRedirects: 'ui.settings.not_whole' as const }),
      ...(isManual && !isHost(host) && { host: host ? ('ui.settings.proxy_host_only' as const) : ('ui.settings.proxy_host_missing' as const) }),
      ...(isManual && isPortWrong && { port: 'ui.settings.proxy_port_range' as const }),
      ...(form.mode === 'script' && !isScript(script) && { script: script ? ('ui.settings.proxy_script_only' as const) : ('ui.settings.proxy_script_missing' as const) }),
    },
  }
}

/** `http://proxy.exemple:3128`, collé dans le champ de l'hôte. `null` : à laisser tel quel, un mot de passe compris. */
export function splitProxy(text: string): Partial<Pick<Form, 'protocol' | 'host' | 'port'>> | null {
  const [, scheme, host = '', port] = text.trim().match(/^(?:(https?|socks[45]):\/\/)?(\[[\da-f:.]+\]|[^\s/@:]+)(?::(\d+))?\/?$/i) ?? []
  if (!host || (!scheme && !port)) return null
  return { ...(scheme && { protocol: scheme.toLowerCase() as ProxyProtocol }), host, ...(port && { port }) }
}

/** Champ que met en cause une erreur `net.proxy_…` ou `net.unrouted`. */
export function proxyFocus(code: string): Field {
  if (code === 'net.proxy_auth') return 'username'
  if (code === 'net.unrouted' || code.startsWith('net.proxy_script')) return 'script'
  return code === 'net.proxy_settings' || code === 'net.proxy_variable' ? 'mode' : 'host'
}
