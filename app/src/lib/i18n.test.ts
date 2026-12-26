import { afterEach, describe, expect, test } from 'vitest'
import en from '../../../locales/en.json'
import fr from '../../../locales/fr.json'
import { clock, failureText, fill, plural, setLanguage, size, t } from './i18n.svelte'

afterEach(() => setLanguage('fr'))

describe('même règle que core/src/i18n.rs', () => {
  test('les accolades doublées ne se montrent qu’une fois', () => {
    expect(fill('{{{{{name}}}}} : absente', { name: 'host' })).toBe('{{host}} : absente')
    expect(fill('{{name}}', { name: 'host' })).toBe('{name}')
  })
  test.each(['a { b', 'a } b', '{nom}', '{name', '{{name}', '{}'])('%s est refusé', (text) => {
    expect(fill(text, { name: 'host' })).toBeNull()
  })
  test('une valeur n’est jamais relue comme un gabarit', () => {
    expect(fill('{path}', { path: '{choices}', choices: 'a' })).toBe('{choices}')
  })
})

describe('catalogues', () => {
  const params = (text: string) => [...text.matchAll(/\{\{|\}\}|\{([^}]*)\}/g)].flatMap((m) => m[1] ?? []).sort()

  test('mêmes clés dans les deux langues', () => {
    expect(Object.keys(en).sort()).toEqual(Object.keys(fr).sort())
  })
  test.each(Object.keys(fr).filter((key) => key.startsWith('ui.')))('%s : texte lisible, mêmes paramètres', (key) => {
    const texts = [fr, en].map((catalog) => (catalog as Record<string, string>)[key]!)
    for (const text of texts) {
      const filled = fill(text, Object.fromEntries(params(text).map((name) => [name, 'x'])))
      expect(filled?.trim(), text).toBeTruthy()
    }
    expect(params(texts[0]!)).toEqual(params(texts[1]!))
  })
})

test('les nombres suivent la langue', () => {
  expect(size(1229).replace(/\s/g, ' ')).toBe('1,2 Ko')
  expect(plural('ui.count.requests', 0)).toBe('0 requête')
  setLanguage('en')
  expect(size(1229)).toBe('1.2 KB')
  expect(plural('ui.count.requests', 0)).toBe('0 requests')
})

test('un code inconnu reste lisible', () => {
  expect(failureText({ code: 'net.dns', params: { host: 'a.example' }, field: null })).toContain('a.example')
  expect(failureText({ code: 'x.y', params: { a: 'b' }, field: null })).toBe('x.y a=b')
  expect(t('ui.app.name')).toBe('IamApi')
})

test('l’heure s’écrit sur 24 heures dans les deux langues', () => {
  const evening = new Date(2026, 11, 23, 20, 34).getTime()
  expect(clock(evening)).toBe('20:34')
  setLanguage('en')
  expect(clock(evening)).toBe('20:34')
})

test('un paramètre qui change le sens de lecture reste entre deux bornes ; un autre reste tel quel', () => {
  expect(fill('Proxy : {proxy}, sans accord.', { proxy: '\u202Eelpmaxe.piege' })).toBe('Proxy : \u2068\u202Eelpmaxe.piege\u2069, sans accord.')
  expect(fill('Proxy : {proxy}.', { proxy: 'xn--entreprise.example:3128' })).toBe('Proxy : xn--entreprise.example:3128.')
})

test('un champ d’OAuth 2.0 vide se nomme comme à l’écran', () => {
  const missing = (field: string) => failureText({ code: 'oauth.missing', params: { field }, field: null })
  expect(missing('clientId')).toContain('« Identifiant client » est vide'.replace(/« /, '«\u00a0').replace(/ »/, '\u00a0»'))
  expect(missing('authorizationUrl')).toContain('Adresse d’autorisation')
  // Un champ que l'écran ne nomme pas garde son nom.
  expect(missing('inconnu')).toContain('inconnu')
})
