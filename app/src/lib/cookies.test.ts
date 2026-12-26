import { expect, test } from 'vitest'
import type { Cookie } from './api'
import { bySite, cookieId, expiryText, matches, readExpiry, toDraft, toExpiry } from './cookies'

const cookie = (domain: string, name: string, path = '/', more: Partial<Cookie> = {}): Cookie => ({
  key: { domain, path, name }, value: null, expiresAt: null, hostOnly: !domain.startsWith('.'), secure: false, httpOnly: false, sameSite: null, ...more,
})

test('filtre : nom, domaine ou chemin, sans accents ni casse', () => {
  const session = cookie('api.boutique.example', 'Session', '/clients')
  for (const text of ['', 'sess', 'BOUTIQUE', '/cli']) expect(matches(session, text), text).toBe(true)
  expect(matches(session, 'autre')).toBe(false)
})

test('filtrer par un hôte montre tous les cookies qu’il recevrait, ceux de ses domaines parents compris', () => {
  const [own, wide, other, twin] = [cookie('api.boutique.example', 'a'), cookie('.boutique.example', 'b'), cookie('boutique.example', 'c'), cookie('.outique.example', 'd')]
  expect([own, wide, other, twin].filter((one) => matches(one, 'api.boutique.example'))).toEqual([own, wide])
  expect(matches(wide, 'boutique.example')).toBe(true)
})

test('groupés par domaine, dans l’ordre reçu', () => {
  const groups = bySite([cookie('a.fr', '1'), cookie('.a.fr', '2'), cookie('a.fr', '3')])
  expect(groups.map(({ domain, cookies }) => [domain, cookies.length])).toEqual([['a.fr', 2], ['.a.fr', 1]])
})

test('deux cookies de même nom et de domaines voisins ne se confondent pas', () => {
  expect(cookieId(cookie('a.fr', 'x').key)).not.toBe(cookieId(cookie('.a.fr', 'x').key))
})

test('la durée de vie se lit en clair', () => {
  const now = Date.parse('2026-12-24T12:00:00Z')
  const MINUTE = 60_000
  expect(expiryText(null, now)).toBe('à la fermeture')
  expect(expiryText(now + 20 * MINUTE, now)).toBe('dans 20 minutes')
  expect(expiryText(now + 3 * 60 * MINUTE, now)).toBe('dans 3 heures')
  expect(expiryText(now + 90 * 24 * 60 * MINUTE, now)).toBe('dans 90 jours')
  // Jamais « dans 0 minute » pour un cookie qui part encore.
  expect(expiryText(now + 10_000, now)).toBe('dans moins d’une minute')
})

test('la date se tape à l’heure de ce poste, et se relit pareille', () => {
  const at = new Date(2027, 0, 3, 10, 12).getTime()
  expect(toExpiry(at)).toBe('2027-01-03 10:12')
  expect(readExpiry('2027-01-03 10:12')).toBe(at)
  expect(readExpiry(' 2027-01-03 ')).toBe(new Date(2027, 0, 3).getTime())
  expect(readExpiry('')).toBeNull()
  for (const text of ['demain', '03/01/2027', '2027-02-31', '2027-01-03 25:00']) expect(readExpiry(text), text).toBeNaN()
})

test('modifier un cookie part de ce qu’il est, sans le point de son domaine', () => {
  expect(toDraft(cookie('.a.fr', 'x', '/p', { secure: true, sameSite: 'lax' }))).toMatchObject({ name: 'x', domain: 'a.fr', path: '/p', hostOnly: false, secure: true, sameSite: 'lax', expiry: '' })
})
