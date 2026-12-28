import { expect, test } from 'vitest'
import type { Settings } from './api'
import { proxyFocus, readForm, splitProxy, toForm } from './settings'

const settings: Settings = {
  language: 'fr', theme: 'dark', zoom: 100, temporaryTabs: true, globalVariables: '', timeoutMs: 30_000, followRedirects: true, maxRedirects: 5, verifyTls: true,
  certificateAuthority: null, clientCertificates: [],
  proxy: { mode: 'manual', protocol: 'http', host: 'proxy.exemple', port: 3128, username: 'moi', hasPassword: true, method: 'basic', bypass: ['localhost', '*.interne'], script: '' },
}
const problems = (change: Partial<ReturnType<typeof toForm>>) => Object.keys(readForm({ ...toForm(settings), ...change }, settings).problems)

test('le formulaire relit ce qu’il montre, sans rien changer d’autre', () => {
  expect(readForm(toForm(settings), settings)).toEqual({
    change: { globalVariables: '', certificateAuthority: null, clientCertificates: [], timeoutMs: 30_000, followRedirects: true, maxRedirects: 5, verifyTls: true, proxy: settings.proxy },
    problems: {},
  })
})

test('port vide : celui du protocole ; exceptions séparées par une virgule, une espace ou un saut de ligne', () => {
  const { change } = readForm({ ...toForm(settings), port: ' ', bypass: ' a.fr,b.fr ;\n10.0.0.1  ,' }, settings)
  expect(change.proxy).toMatchObject({ port: null, bypass: ['a.fr', 'b.fr', '10.0.0.1'] })
})

test('ce qui n’est pas un nombre entier se refuse à son champ, un champ vidé aussi', () => {
  expect(problems({ timeout: '0', maxRedirects: '0' })).toEqual([])
  expect(problems({ timeout: '1,5', maxRedirects: '-1' })).toEqual(['timeout', 'maxRedirects'])
  expect(problems({ timeout: '', maxRedirects: '5000000000' })).toEqual(['timeout', 'maxRedirects'])
  expect(problems({ port: '0' })).toEqual(['port'])
  expect(problems({ port: '65536' })).toEqual(['port'])
})

test('hôte du proxy : un nom ou une adresse, seulement en mode manuel', () => {
  for (const host of ['proxy', '10.0.0.1', '[::1]', '::1']) expect(problems({ host }), host).toEqual([])
  for (const host of ['', 'http://proxy', 'proxy:3128', 'moi@proxy', 'a b']) expect(problems({ host }), host).toEqual(['host'])
  expect(problems({ host: '', port: 'x', mode: 'system' })).toEqual([])
  // Quitter le mode manuel ne perd pas ce qui était saisi, sauf ce qui ne se lit pas.
  expect(readForm({ ...toForm(settings), port: 'x', mode: 'off' }, settings).change.proxy).toMatchObject({ mode: 'off', host: 'proxy.exemple', port: 3128 })
})

test('script du proxy : une adresse sans compte ou un chemin entier, seulement dans son mode', () => {
  const inMode = (script: string) => problems({ mode: 'script', script })
  for (const script of ['http://pac.exemple/proxy.pac', 'HTTPS://pac.exemple:8443/p?site=a', 'http://wpad', 'file:///C:/proxy.pac', '/etc/proxy.pac', 'C:\\Mes documents\\proxy.pac', 'd:/proxy.pac', '\\\\serveur\\partage\\proxy.pac', ' /etc/proxy.pac ']) expect(inMode(script), script).toEqual([])
  for (const script of ['', '  ', 'proxy.pac', 'pac.exemple/proxy.pac', 'http://moi:mdp@pac.exemple/', 'http://', 'ftp://pac.exemple/', 'data:text/plain,1']) expect(inMode(script), script).toEqual(['script'])
  expect(problems({ script: '' })).toEqual([])
  expect(readForm({ ...toForm(settings), mode: 'script', script: ' /etc/proxy.pac ', host: '' }, settings).change.proxy).toMatchObject({ mode: 'script', script: '/etc/proxy.pac' })
})

test('une adresse de proxy collée remplit ses champs, sans son mot de passe', () => {
  expect(splitProxy('http://proxy.exemple:8080/')).toEqual({ protocol: 'http', host: 'proxy.exemple', port: '8080' })
  expect(splitProxy(' SOCKS5://[::1]:1080 ')).toEqual({ protocol: 'socks5', host: '[::1]', port: '1080' })
  expect(splitProxy('proxy.exemple:3128')).toEqual({ host: 'proxy.exemple', port: '3128' })
  expect(splitProxy('https://proxy.exemple')).toEqual({ protocol: 'https', host: 'proxy.exemple' })
  for (const text of ['proxy.exemple', '::1', 'http://moi:secret@proxy:8080', 'http://moi@proxy:8080', 'ftp://proxy:21', '']) expect(splitProxy(text), text).toBeNull()
})

test('chaque refus du proxy mène au champ qu’il met en cause', () => {
  expect(proxyFocus('net.proxy_auth')).toBe('username')
  expect(proxyFocus('net.proxy_unreachable')).toBe('host')
  expect(proxyFocus('net.proxy_script_timeout')).toBe('script')
  expect(proxyFocus('net.unrouted')).toBe('script')
  expect(proxyFocus('net.proxy_variable')).toBe('mode')
})

test('a client certificate needs a server and a file', () => {
  const certificate = { id: 'c', domain: ' a.test ', kind: 'pem' as const, certificatePath: '/c.pem', keyPath: '', hasPassphrase: false, passphrase: null, disabled: false }
  expect(problems({ certificates: [certificate] })).toEqual([])
  expect(problems({ certificates: [{ ...certificate, domain: ' ' }] })).toEqual(['certificates'])
  expect(problems({ certificates: [{ ...certificate, certificatePath: '' }] })).toEqual(['certificates'])
  expect(readForm({ ...toForm(settings), certificates: [certificate] }, settings).change.clientCertificates[0]?.domain).toBe('a.test')
})

test('un objet JSON global conserve les types et refuse les noms réservés', () => {
  const valid = '{"account":{"id":12},"flag":false}'
  const before = { ...settings, globalVariables: valid }
  expect(readForm(toForm(before), before).change.globalVariables).toBe(valid)
  for (const globalVariables of ['null', '[1]', '{', '{"process.env":0}', '{"process.env.KEY":"x"}', '{"":1}', '{"x":"'+ 'é'.repeat(524288) + '"}']) {
    const { change, problems } = readForm({ ...toForm(before), globalVariables }, before)
    expect(problems.globalVariables).toBe('ui.settings.globals_invalid')
    expect(change.globalVariables).toBe(valid)
  }
})
