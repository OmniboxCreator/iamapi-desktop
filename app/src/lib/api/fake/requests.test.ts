import { expect, test } from 'vitest'
import type { RequestFile } from '../index'
import type { Write } from '../types'
import { Core } from './core'
import { nameOf } from './documents'
import { tokenCommands } from './oauth'
import { previewCommands, sendCommands } from './requests'

const environment = 'environments/Production.yml'

/** Une requête de la collection, sa partie `http` changée, l'environnement protégé affiché. */
function opened(http: RequestFile['http']) {
  const core = new Core(new URLSearchParams('speed=1000'))
  const [collection] = core.world.collections
  collection!.environment = environment
  const found = core.world.find(collection!, 'Clients/Supprimer un client.yml')
  const value = found.value as RequestFile
  found.value = { ...value, http: { ...value.http, ...http } }
  const { id: doc, revision } = core.world.openItem(collection!, found, nameOf(found))
  const send = (id: string, confirmed: Array<Write>, scripts = false) => sendCommands(core).requestSend({ doc, revision, environment, send: id, confirmed, insecure: false, allowMissing: false, scripts, answers: [] })
  const preview = (used = environment) => previewCommands(core).requestPreview({ doc, revision, environment: used, answers: [] })
  return { core, collection: collection!, doc, revision, send, preview }
}

test('un environnement protégé ne reçoit que ce qui a été confirmé, méthode en majuscules', async () => {
  const { send, preview } = opened({ method: 'delete' })
  const { method, address, writes } = await preview()
  expect(writes).toEqual([{ method: 'DELETE', address }])
  expect(method).toBe('DELETE')
  await expect(send('a', [])).rejects.toMatchObject({ code: 'ui.environment_protected' })
  await expect(send('b', [{ method: 'PUT', address }])).rejects.toMatchObject({ code: 'ui.doc_stale' })
  expect((await send('c', writes)).method).toBe('DELETE')
})

test('une demande de jeton se confirme aussi, pour un GET, tant qu’elle partirait', async () => {
  const auth = { type: 'oauth2', flow: 'client_credentials', accessTokenUrl: '{{host}}/jeton', credentials: { clientId: 'a' } }
  const { core, doc, revision, send, preview } = opened({ method: 'GET', auth } as RequestFile['http'])
  const { writes } = await preview()
  expect(writes).toEqual([{ method: 'POST', address: 'https://api.boutique.example/jeton' }])
  await expect(send('a', [])).rejects.toMatchObject({ code: 'ui.environment_protected' })
  await send('b', writes)
  expect((await preview()).writes).toEqual([])
  await send('c', [])
  const fetch = (id: string, confirmed: Array<Write>) => tokenCommands(core).tokenFetch({ doc, revision, environment, send: id, confirmed })
  await expect(fetch('d', [])).rejects.toMatchObject({ code: 'ui.environment_protected' })
  expect(await fetch('e', writes)).toMatchObject({ state: 'valid', writes })
})

test('ne pas contrôler un certificat vaut pour le serveur de cet environnement, pas pour les autres', async () => {
  const { core, collection, doc, revision, preview } = opened({ method: 'GET' })
  await previewCommands(core).docVerifyTls({ doc, revision, verify: false })
  expect((await preview()).verifyTls).toBe(false)
  collection.environment = 'environments/Recette.yml'
  expect((await preview(collection.environment)).verifyTls).toBe(true)
})

test('les résultats dépendent de l’accord que tient Rust, pas de ce qu’annonce l’écran', async () => {
  const { core, collection, send } = opened({ method: 'GET' })
  core.options.set('checks', '')
  expect((await send('a', [])).checks).toEqual([])
  await expect(send('b', [], true)).rejects.toMatchObject({ code: 'ui.doc_stale' })
  await previewCommands(core).scriptsAllow({ collection: collection.id, modules: false })
  await expect(send('c', [])).rejects.toMatchObject({ code: 'ui.doc_stale' })
  expect((await send('d', [], true)).checks).toMatchObject([{ failure: null }, { failure: expect.stringContaining('AssertionError') }])
})
