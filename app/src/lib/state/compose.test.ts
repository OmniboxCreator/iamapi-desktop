import { expect, test, vi } from 'vitest'
import type { RequestFile, Token } from '../api'
import { send } from './actions'
import { allowFile, cancelToken, obtainToken, parentOfFile, tokenSubject, verifyTls } from './compose'
import { hold } from './held.svelte'
import { failure, later, openWith, pending, PRODUCTION, request, settled } from './testing'

const OAUTH = { auth: { type: 'oauth2', flow: 'client_credentials' } } as RequestFile['http']
const VALID: Token = { state: 'valid', expiresAt: null, writes: [] }

test('un accord cite la dernière frappe, et un refus ne relit rien', async () => {
  const { ws, doc, names, last } = await openWith([request('a')], { filesAllow: () => false })
  ws.documents.editValue<RequestFile>(doc, (file) => ({ ...file, http: { ...file.http, url: '/b' } }))
  const before = names().length
  expect(await allowFile(ws, doc)).toBe(false)
  expect(names().slice(before)).toEqual(['docDraft', 'filesAllow'])
  expect(last('filesAllow')).toEqual({ doc: 'a', revision: 2 })
  expect(ws.dialogs.message).toMatchObject({ isFailure: false })
})

test('le jeton se lit avec l’aperçu, et seulement pour OAuth 2.0', async () => {
  const plain = await openWith([request('a')])
  await plain.ws.contexts.refresh(plain.doc)
  expect(plain.names()).not.toContain('tokenRead')
  const own = await openWith([request('a', {}, OAUTH)], { tokenRead: () => VALID })
  await own.ws.contexts.refresh(own.doc)
  expect(own.ws.contexts.of('a').token).toEqual(VALID)
  const inherited = await openWith([request('a')], { tokenRead: () => VALID, requestPreview: () => ({ address: '', headers: [], missing: [], auth: { kind: 'oauth2', origin: { level: 'collection', name: '', path: '' } } }) })
  await inherited.ws.contexts.refresh(inherited.doc)
  expect(inherited.ws.contexts.of('a').token).toEqual(VALID)
  // Commande en échec, ou coffre fermé : état inconnu, sans rien casser d'autre.
  const unknown = await openWith([request('a', {}, OAUTH)], { tokenRead: () => Promise.reject(failure('ui.internal')) })
  await unknown.ws.contexts.refresh(unknown.doc)
  expect(unknown.ws.contexts.of('a')).toMatchObject({ token: null, failure: null })
  expect(unknown.ws.dialogs.message).toBeNull()
})

test('demander un jeton : le navigateur attendu se voit, un second clic ne redemande pas, l’état suit', async () => {
  const answer = pending<Token>()
  let token: Token = { state: 'none', expiresAt: null, writes: [] }
  const { ws, doc, calls, emit, last } = await openWith([request('a', {}, OAUTH)], { tokenRead: () => token, tokenFetch: () => answer.promise })
  const asked = obtainToken(ws, doc)
  await settled()
  expect(await obtainToken(ws, doc)).toBe(false)
  const { id } = ws.tokens.of('a').asking!
  expect(last('tokenFetch')).toMatchObject({ doc: 'a', environment: 'environments/Recette.yml', send: id })
  emit({ type: 'sendProgress', send: id, phase: 'authorize', at: 5 })
  expect(ws.tokens.of('a').asking?.isBrowsing).toBe(true)
  token = VALID
  answer.resolve(VALID)
  expect(await asked).toBe(true)
  expect(ws.tokens.of('a').asking).toBeNull()
  expect(ws.contexts.of('a').token).toEqual(VALID)
  expect(calls.filter(([name]) => name === 'tokenFetch')).toHaveLength(1)
})

test('dans un environnement protégé, demander un jeton se confirme ; renoncer ne contacte personne', async () => {
  const writes = [{ method: 'POST', address: 'https://sso.example/jeton' }]
  const { ws, doc, last, names } = await openWith([request('a', {}, OAUTH)], { tokenRead: () => ({ ...VALID, writes }), tokenFetch: () => VALID }, PRODUCTION)
  const answered = async (choice: string) => {
    const asked = obtainToken(ws, doc)
    await vi.waitFor(() => expect(ws.dialogs.question?.subject).toBe('POST https://sso.example/jeton'))
    ws.dialogs.answer(choice)
    return asked
  }
  expect(await answered('cancel')).toBeNull()
  expect(names()).not.toContain('tokenFetch')
  expect(await answered('send')).toBe(true)
  expect(last('tokenFetch')).toMatchObject({ environment: PRODUCTION, confirmed: writes })
})

test('une valeur abandonnée avant la demande se lit encore, le jeton obtenu', async () => {
  const { ws, doc } = await openWith([request('a', {}, OAUTH)], { tokenRead: () => VALID, tokenFetch: () => VALID })
  hold(ws, { doc: 'a', spot: '/x', label: 'Mot de passe', save: () => Promise.reject(failure('secrets.no_key')), isWanted: () => false }).set('x')
  expect(await obtainToken(ws, doc)).toBe(true)
  expect(ws.dialogs.message).toMatchObject({ isFailure: true, text: expect.stringMatching(/^Jeton obtenu\. .*abandonnée/) })
})

test('un refus reste jusqu’à ce que la configuration ou l’environnement change ; annuler n’en est pas un', async () => {
  let code = 'oauth.refused'
  const { ws, doc, last } = await openWith([request('a', {}, OAUTH)], { tokenRead: () => VALID, tokenFetch: () => Promise.reject(failure(code)) })
  await obtainToken(ws, doc)
  expect(ws.tokens.of('a')).toMatchObject({ failure: { code: 'oauth.refused' }, subject: tokenSubject(ws, doc) })
  ws.documents.editValue<RequestFile>(doc, (file) => ({ ...file, http: { ...file.http, url: '/b' } }))
  expect(ws.tokens.of('a').subject).not.toBe(tokenSubject(ws, doc))
  code = 'ui.cancelled'
  const asked = obtainToken(ws, doc)
  const { id } = ws.tokens.of('a').asking ?? { id: '' }
  await cancelToken(ws, doc)
  if (id) expect(last('sendCancel')).toEqual({ send: id })
  await asked
  expect(ws.tokens.of('a').failure).toBeNull()
})

test('un envoi refusé par le serveur de jetons se lit aussi à l’authentification', async () => {
  const { ws, doc } = await openWith([request('a', {}, OAUTH)], { tokenRead: () => VALID, requestSend: () => Promise.reject({ ...failure('oauth.missing', { field: 'clientId' }), field: '/http/auth/credentials/clientId' }) })
  await send(ws)
  expect(ws.tokens.of('a').failure?.field).toBe('/http/auth/credentials/clientId')
  expect(ws.tokens.of('a').subject).toBe(tokenSubject(ws, doc))
})

test('fermer l’onglet pendant l’attente arrête la demande', async () => {
  const answer = pending<Token>()
  const { ws, doc, last } = await openWith([request('a', {}, OAUTH), request('b')], { tokenRead: () => VALID, tokenFetch: () => answer.promise })
  const asked = obtainToken(ws, doc)
  await later(5)
  const { id } = ws.tokens.of('a').asking!
  await ws.discard('a')
  expect(last('sendCancel')).toEqual({ send: id })
  answer.reject(failure('ui.cancelled'))
  expect(await asked).toBe(false)
  expect(ws.tokens.of('a').asking).toBeNull()
})

test('le certificat est un choix de ce poste : le brouillon n’en sait rien, une frappe pendant l’appel reste', async () => {
  const answer = pending<unknown>()
  let isChecked = true
  const { ws, doc, last } = await openWith([request('a')], { docVerifyTls: () => answer.promise, requestPreview: () => ({ method: 'GET', address: '', headers: [], missing: [], writes: [], verifyTls: isChecked }) })
  const asked = verifyTls(ws, doc, false)
  await settled()
  ws.documents.editValue<RequestFile>(doc, (file) => ({ ...file, http: { ...file.http, url: '/tapée' } }))
  isChecked = false
  answer.resolve(undefined)
  await asked
  expect(last('docVerifyTls')).toEqual({ doc: 'a', revision: 1, verify: false })
  expect(ws.contexts.of('a').preview?.verifyTls).toBe(false)
  expect((doc.value as RequestFile).http?.url).toBe('/tapée')
})

test('fichier qui transmet l’authentification', () => {
  expect(['Clients/Pro/folder.yml', 'folder.yml', 'opencollection.yml'].map(parentOfFile)).toEqual(['Clients/Pro', '', ''])
})

test('un envoi refusé pendant une demande de jeton laisse la demande à l’écran, annulable', async () => {
  const answer = pending<Token>()
  const { ws, doc } = await openWith([request('a', {}, OAUTH)], { tokenRead: () => VALID, tokenFetch: () => answer.promise, requestSend: () => Promise.reject(failure('oauth.refused')) })
  const asked = obtainToken(ws, doc)
  await later(5)
  const { asking } = ws.tokens.of('a')
  await send(ws)
  expect(ws.tokens.of('a')).toMatchObject({ asking, failure: { code: 'oauth.refused' } })
  answer.resolve(VALID)
  await asked
  expect(ws.tokens.of('a')).toMatchObject({ asking: null, failure: null })
})

test('le navigateur attend l’utilisateur : c’est dit, pour une demande comme pour un envoi', async () => {
  const { ws, emit } = await openWith([request('a')])
  emit({ type: 'sendProgress', send: 'x', phase: 'authorize', at: 1 })
  expect(ws.dialogs.announcement.text).toBe('Donnez votre accord dans votre navigateur')
})
