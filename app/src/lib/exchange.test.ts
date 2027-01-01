import { expect, test } from 'vitest'
import type { Exchange } from './api'
import { advice, headline, isUnsent, laps, remarks, split, stages, ticks } from './exchange'

test('les phases se suivent, sans celles qui n’ont pas eu lieu', () => {
  const found = laps({ dns: 4, connect: 11, proxy: null, tls: null, send: 1, wait: 41, download: 4, total: 61 })
  expect(found.map((lap) => [lap.phase, lap.start])).toEqual([['dns', 0], ['connect', 4], ['send', 15], ['wait', 16], ['download', 57]])
})

test('graduations rondes, de 3 à 7 quelle que soit la durée', () => {
  expect(ticks(84)).toEqual([0, 20, 40, 60, 80])
  for (const total of [1, 7, 84, 133, 999, 12_345, 1e6]) {
    expect(ticks(total).length, String(total)).toBeGreaterThanOrEqual(2)
    expect(ticks(total).length, String(total)).toBeLessThanOrEqual(7)
  }
})

test('un échec avant l’envoi dit que rien n’est parti', () => {
  const steps = [{ phase: 'dns', at: 0 }, { phase: 'connect', at: 4 }, { phase: 'tls', at: 15 }] as const
  expect(stages([...steps])).toEqual([
    { phase: 'dns', state: 'done', ms: 4 },
    { phase: 'connect', state: 'done', ms: 11 },
    { phase: 'tls', state: 'broken', ms: null },
    { phase: 'send', state: 'pending', ms: null },
  ])
  expect(isUnsent([...steps])).toBe(true)
  const sent = [...steps, { phase: 'send', at: 38 }, { phase: 'wait', at: 39 }] as Parameters<typeof stages>[0]
  expect(isUnsent(sent)).toBe(false)
  expect(stages(sent).map((stage) => stage.state)).toEqual(['done', 'done', 'done', 'done', 'broken'])
})

test('gestes proposés selon l’erreur', () => {
  const remedies = (code: string) => advice({ code, params: {}, field: null }).map((entry) => entry.remedy)
  expect(remedies('net.tls_expired')).toEqual(['copy', 'retry', 'insecure'])
  expect(remedies('net.tls_revoked')).toEqual([])
  expect(remedies('net.timeout_wait')).toEqual(['retry'])
  expect(remedies('oauth.timeout')).toEqual(['token', 'auth'])
  expect(remedies('oauth.callback_url')).toEqual(['auth'])
  expect(remedies('request.auth_unsupported_inherited')).toEqual(['source', 'auth'])
  expect(remedies('request.file_outside')).toEqual(['file', 'body'])
  // Le dossier de données ne se joint jamais : aucun accord n'est proposé.
  expect(remedies('request.file_data')).toEqual(['body'])
  expect(advice({ code: 'ui.proxy_unconfirmed', params: { proxy: 'proxy.example:3128' }, field: null }).map((entry) => entry.remedy)).toEqual(['proxy'])
  expect(remedies('net.cookies_unsent')).toEqual(['cookies', 'headers'])
  expect(remedies('net.proxy_auth')).toEqual(['settings', 'retry'])
  expect(remedies('net.unrouted')).toEqual(['settings', 'retry'])
})

test('le proxy qu’écrit une collection ne se corrige pas dans les réglages d’IamApi', () => {
  expect(advice({ code: 'net.proxy_unreachable', params: {}, field: null }, true).map((entry) => entry.remedy)).toEqual(['collection', 'retry'])
  // Celui des réglages se contrôle avant de s'enregistrer : ces refus ne visent que le sien.
  expect(advice({ code: 'request.proxy_host', params: {}, field: null }).map((entry) => entry.remedy)).toEqual(['collection'])
})

test('un proxy dont l’adresse est masquée ne se propose pas : on n’accepte que ce qu’on lit', () => {
  const [hidden] = advice({ code: 'ui.proxy_unconfirmed', params: { proxy: '•••:3128' }, field: null })
  expect(hidden?.remedy).toBeNull()
})

test.each(['proxy.entrepr\u0456se.example:3128', '\u202Eelpmaxe.tnahcem:3128', '•••:3128', ''])('« %s » ne se propose pas non plus : il ne se lit pas', (proxy) => {
  expect(advice({ code: 'ui.proxy_unconfirmed', params: { proxy }, field: null })[0]?.remedy).toBeNull()
})

test('un certificat périmé dit l’heure exacte, dans celle de ce poste', () => {
  const failure = { code: 'net.tls_expired', params: { host: 'a.example', issuer: 'CN=Autorité', date: '2026-12-02T22:59:00Z' }, field: null }
  const found = headline(failure, Date.parse('2026-12-23T13:32:00Z'))!
  expect(found.title).toBe('Le certificat de a.example a expiré il y a 20 jours')
  expect(found.facts[0]![1]).toBe(new Intl.DateTimeFormat('fr', { dateStyle: 'long', timeStyle: 'short' }).format(Date.parse('2026-12-02T22:59:00Z')))
})

test('le titre d’un échec est une phrase, pas un nom de fichier', () => {
  expect(split('Le nom est introuvable : vérifiez-le.')).toEqual(['Le nom est introuvable.', 'Vérifiez-le.'])
  expect(split('Factures/folder.yml\u00a0: l’authentification est refusée. Rien n’est parti.')).toEqual(['Factures/folder.yml\u00a0: l’authentification est refusée.', 'Rien n’est parti.'])
  expect(split('a.yml : illisible.')).toEqual(['a.yml : illisible.', ''])
  expect(split('Tout court.')).toEqual(['Tout court.', ''])
})

test('un proxy saisi qui n’a pas servi se dit à côté du statut', () => {
  const exchange = { tls: null, endUnconfirmed: false, discarded: 0, redirects: [], proxySetAside: true } as unknown as Exchange
  expect(remarks(exchange)).toEqual(['Proxy des réglages non employé\u00a0: cette adresse est sur ce poste.'])
  expect(remarks({ ...exchange, proxySetAside: false })).toEqual([])
  const scriptSkipped = { code: 'net.proxy_script_unread', params: { place: 'pac.exemple' }, field: null }
  expect(remarks({ ...exchange, proxySetAside: false, scriptSkipped })).toEqual([expect.stringMatching(/pac\.exemple.*La requête est partie sans lui\.$/)])
})
