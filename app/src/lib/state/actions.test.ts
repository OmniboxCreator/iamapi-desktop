// Gestes dont une erreur coûte cher : écrire en production, perdre un secret, envoyer autre chose que l'écran.

import { afterEach, describe, expect, test, vi } from 'vitest'
import type { AppEvent, Exchange, RequestFile, Write } from '../api'
import { rowKey, type TreeRow } from '../tree'
import { cancelSend, copy, openCurl, reopen, saveActive, saveVariable, selectEnvironment, send, storeSecret, zoom } from './actions'
import { hold, type Slot } from './held.svelte'
import { closeCollection, renameItem, trashItem } from './items'
import type { Workspace } from './workspace.svelte'
import { collection, failure, later, openWith, pending, PRODUCTION, request, settled } from './testing'

vi.stubGlobal('document', { querySelector: () => null })
afterEach(() => void vi.useRealTimers())

const put = request('put', {}, { method: 'PUT' })
/** Attend la question posée, puis y répond. */
async function reply(ws: Awaited<ReturnType<typeof openWith>>['ws'], choice: string | null, isChecked = false) {
  await vi.waitFor(() => expect(ws.dialogs.question).not.toBeNull())
  const { question } = ws.dialogs
  ws.dialogs.answer(choice, '', isChecked)
  return question!
}

test('les réponses ne servent qu’à cet envoi et précèdent la confirmation de production', async () => {
  const requestPreview = ({ answers }: { answers: Array<[string, string]> }) => {
    const address = 'https://exemple/' + (answers[0]?.[1] ?? '{{?Compte}}')
    const missing = answers.length ? [] : [{ name: '?Compte', secret: false }]
    return { method: 'PUT', address, headers: [], missing, writes: [{ method: 'PUT', address }] }
  }
  const { ws, names, last } = await openWith([put], { requestPreview }, PRODUCTION)
  const sending = send(ws)
  await vi.waitFor(() => expect(ws.dialogs.question?.input?.label).toBe('Compte'))
  ws.dialogs.answer('continue', '42')
  expect((await reply(ws, 'send')).subject).toBe('PUT https://exemple/42')
  await sending
  expect(last('requestSend')).toMatchObject({ answers: [['?Compte', '42']] })
  const next = send(ws)
  expect((await reply(ws, 'cancel')).input?.value).toBe('')
  await next
  expect(names().filter((name) => name === 'requestSend')).toHaveLength(1)
})

describe('une requête qu’un script appelle attend des valeurs pendant l’envoi', () => {
  const asking = { type: 'sendQuestion', send: 'x', request: 'auth/code', names: ['?Code', '?Lieu'] } satisfies AppEvent

  test('chacune se demande à son tour, en disant pour quelle requête, une fois finie la question déjà posée', async () => {
    const { ws, emit, last } = await openWith([put])
    const other = ws.dialogs.ask({ title: 'autre', choices: [{ id: 'oui', label: 'Oui' }], initial: 'oui' })
    emit(asking)
    await settled()
    expect(ws.dialogs.question?.title).toBe('autre')
    ws.dialogs.answer('oui')
    expect(await other).toBe('oui')
    for (const [label, value] of [['Code', '42'], ['Lieu', 'Lyon']]) {
      await vi.waitFor(() => expect(ws.dialogs.question).toMatchObject({ subject: 'auth/code', input: { label, value: '' } }))
      ws.dialogs.answer('continue', value)
    }
    await settled()
    expect(last('sendAnswer')).toEqual({ send: 'x', values: ['42', 'Lyon'] })
  })

  test.each(['cancel', null])('renoncer (%s) à une seule arrête tout l’envoi', async (choice) => {
    const { ws, emit, last } = await openWith([put])
    emit(asking)
    await reply(ws, choice)
    await settled()
    expect(ws.dialogs.question).toBeNull()
    expect(last('sendAnswer')).toEqual({ send: 'x', values: null })
  })
})

describe('écrire dans un environnement protégé', () => {
  const PUT = { method: 'PUT', address: `https://${PRODUCTION}/clients` }
  const TOKEN = { method: 'POST', address: 'https://sso.example/jeton' }
  /** Ce que Rust dit que l'envoi écrirait. */
  const writing = (method: string, writes: Array<Write>) => ({ requestPreview: () => ({ method, address: PUT.address, headers: [], missing: [], auth: { kind: 'oauth2', origin: { level: 'collection', name: '', path: '' } }, writes }) })

  test.each([
    ['PUT', [PUT], /modifie des données réelles/],
    ['GET', [TOKEN], /a besoin d’un jeton/],
    ['PUT', [TOKEN, PUT], /modifie des données réelles/],
  ])('%s : la question cite chaque écriture, demande de jeton comprise, et l’envoi porte ce qui a été accepté', async (method, writes, text) => {
    const { ws, last } = await openWith([put], writing(method, writes), PRODUCTION)
    const sending = send(ws)
    const question = await reply(ws, 'send')
    await sending
    expect(question).toMatchObject({ subject: writes.map((write) => `${write.method} ${write.address}`).join('\n'), text: expect.stringMatching(text), initial: 'cancel', warning: 'production' })
    expect(last('requestSend')).toMatchObject({ environment: PRODUCTION, confirmed: writes })
  })

  test('sans rien à écrire, rien n’est demandé ni confirmé', async () => {
    const { ws, last } = await openWith([put], writing('GET', []), PRODUCTION)
    await send(ws)
    expect(last('requestSend')).toMatchObject({ confirmed: [] })
  })

  test('ailleurs non plus, quoi que l’envoi écrive', async () => {
    const { ws, last } = await openWith([put], writing('PUT', [TOKEN, PUT]))
    await send(ws)
    expect(last('requestSend')).toMatchObject({ confirmed: [] })
  })

  test('un jeton expiré depuis l’aperçu se confirme : ce qui partirait se relit à chaque envoi', async () => {
    let writes: Array<Write> = []
    const { ws, last } = await openWith([put], { requestPreview: () => writing('GET', writes).requestPreview() }, PRODUCTION)
    await send(ws)
    writes = [TOKEN]
    const sending = send(ws)
    await reply(ws, 'send')
    await sending
    expect(last('requestSend')).toMatchObject({ confirmed: [TOKEN] })
  })

  test.each([['cancel'], [null]])('renoncer (%s) n’envoie rien', async (choice) => {
    const { ws, names } = await openWith([put], writing('PUT', [PUT]), PRODUCTION)
    const sending = send(ws)
    await reply(ws, choice)
    await sending
    expect(names()).not.toContain('requestSend')
  })

  test('un fichier relu pendant la question ne part pas à la place de ce qu’elle citait', async () => {
    const { ws, doc, names, emit } = await openWith([put], writing('PUT', [PUT]), PRODUCTION)
    const sending = send(ws)
    await vi.waitFor(() => expect(ws.dialogs.question).not.toBeNull())
    // Même révision : Rust n'a reçu aucun brouillon entre-temps.
    emit({ type: 'docChanged', doc: { ...request('put', { base: 'v2' }, { method: 'PUT', body: { type: 'json', data: '{}' } }) } })
    await reply(ws, 'send')
    await sending
    expect(names()).not.toContain('requestSend')
    expect(ws.sends.of(doc.id).broken?.failure.code).toBe('ui.doc_stale')
  })
})

describe('l’adresse que cite la question', () => {
  const answer = (address: string, method = 'PUT') => ({ method, address, headers: [], missing: [], writes: [{ method, address }] })

  test('part telle quelle, même si une variable change pendant la question : Rust refuse alors l’envoi', async () => {
    const world = { host: 'https://api.boutique.example' }
    const { ws, doc, last, emit } = await openWith([put], { requestPreview: () => answer(world.host) }, PRODUCTION)
    const sending = send(ws)
    await vi.waitFor(() => expect(ws.dialogs.question).not.toBeNull())
    world.host = 'https://autre.example'
    emit({ type: 'variablesChanged', collection: 'c' })
    await vi.waitFor(() => expect(ws.contexts.of(doc.id).preview?.address).toBe(world.host))
    expect((await reply(ws, 'send')).subject).toBe('PUT https://api.boutique.example')
    await sending
    expect(last('requestSend')).toMatchObject({ confirmed: [{ method: 'PUT', address: 'https://api.boutique.example' }] })
  })

  test('est celle du fichier relu sans brouillon, même à révision égale', async () => {
    const files = { put: '/clients' }
    const { ws, doc, last, emit } = await openWith([put], { requestPreview: () => answer(files.put, files.put === '/clients' ? 'PUT' : 'DELETE') }, PRODUCTION)
    expect(ws.contexts.of(doc.id).preview?.address).toBe('/clients')
    files.put = '/clients/4182'
    emit({ type: 'docChanged', doc: request('put', { base: 'v2' }, { method: 'DELETE', url: files.put }) })
    const sending = send(ws)
    expect((await reply(ws, 'send')).subject).toBe('DELETE /clients/4182')
    await sending
    expect(last('requestSend')).toMatchObject({ confirmed: [{ method: 'DELETE', address: '/clients/4182' }] })
  })
})

describe('changer d’environnement', () => {
  const real = (environment: string) => ({ method: '', address: `https://${environment}/clients`, headers: [], missing: [] })

  test('l’ancien serveur ne se lit plus, même pendant que le nouveau se calcule', async () => {
    const slow = pending<unknown>()
    const { ws, doc } = await openWith([put], { requestPreview: ({ environment }: { environment: string }) => (environment === PRODUCTION ? slow.promise : real(environment)) })
    expect(ws.contexts.of(doc.id).preview).not.toBeNull()
    void selectEnvironment(ws, PRODUCTION)
    await vi.waitFor(() => expect(ws.environment?.path).toBe(PRODUCTION))
    expect(ws.contexts.of(doc.id).preview).toBeNull()
    slow.resolve(real(PRODUCTION))
    await vi.waitFor(() => expect(ws.contexts.of(doc.id).preview?.address).toContain('Production'))
  })

  test.each([
    ['revenir sur un onglet déjà lu', (ws: Workspace) => ws.activate('a')],
    ['fermer celui qui le cachait', (ws: Workspace) => ws.close('b')],
  ])('%s montre le nouveau serveur', async (_, back) => {
    const { ws } = await openWith([request('a'), request('b')])
    await ws.activate('b')
    await selectEnvironment(ws, PRODUCTION)
    await back(ws)
    expect(ws.doc?.id).toBe('a')
    await vi.waitFor(() => expect(ws.contexts.of('a').preview?.address).toBe(`https://${PRODUCTION}/clients`))
  })
})

describe('annuler', () => {
  test('avant que Rust connaisse l’envoi : rien ne part', async () => {
    const draft = pending<unknown>()
    const { ws, doc, names } = await openWith([put], { docDraft: () => draft.promise })
    ws.documents.editValue<RequestFile>(doc, (file) => ({ ...file, http: { ...file.http, url: '/b' } }))
    const sending = send(ws)
    await vi.waitFor(() => expect(ws.sends.of(doc.id).current).not.toBeNull())
    await cancelSend(ws)
    draft.resolve({ state: 'draft', issues: [] })
    await sending
    expect(names()).not.toContain('requestSend')
    expect(names()).not.toContain('sendCancel')
    expect(ws.sends.of(doc.id).broken?.failure.code).toBe('ui.cancelled')
  })

  test('une fois parti : Rust l’arrête, sous le même identifiant', async () => {
    const answer = pending<Exchange>()
    const { ws, last } = await openWith([put], { requestSend: () => answer.promise, sendCancel: () => answer.reject(failure('ui.cancelled')) })
    const sending = send(ws)
    await vi.waitFor(() => expect(last('requestSend')).toBeDefined())
    await cancelSend(ws)
    await sending
    expect(last('sendCancel')).toEqual({ send: last('requestSend')!.send })
  })
})

test('l’attente garde l’adresse et l’environnement de l’envoi, pas ceux de l’écran', async () => {
  const answer = pending<Exchange>()
  const { ws, doc, emit } = await openWith([put], { requestSend: () => answer.promise })
  void send(ws)
  await vi.waitFor(() => expect(ws.sends.of(doc.id).current?.address).toContain('https'))
  emit({ type: 'collectionChanged', collection: { ...collection, environment: PRODUCTION } })
  await settled()
  expect(ws.contexts.of(doc.id).preview?.address).toContain('Production')
  expect(ws.sends.of(doc.id).current).toMatchObject({ address: `https://${collection.environment}/clients`, environment: { name: 'Recette' } })
})

test('un document en texte ne s’envoie pas, et le dit', async () => {
  const { ws, names } = await openWith([request('a', { content: { type: 'value', value: { http: { url: '/a', headers: 'oops' } } } })])
  await send(ws)
  expect(names()).not.toContain('requestSend')
  expect(ws.dialogs.message?.text).toContain('formulaire')
})

describe('secrets', () => {
  const place = () => true
  /** Valeur tapée dans un champ, que le coffre refuse sauf indication contraire. */
  function type(ws: Workspace, slot: Partial<Slot> & { doc: string }) {
    const held = hold(ws, { spot: '/jeton', label: 'Jeton', save: () => Promise.reject(failure('secrets.no_key')), ...slot })
    held.set('x')
    return held
  }

  test.each([['envoyer', send], ['enregistrer', saveActive]])('%s redit à chaque fois pourquoi le geste n’a pas lieu', async (_, act) => {
    const { ws, doc, names } = await openWith([put])
    ws.documents.editValue<RequestFile>(doc, (file) => ({ ...file, http: { ...file.http, url: '/b' } }))
    type(ws, { doc: doc.id })
    for (let i = 0; i < 2; i++) {
      await act(ws)
      expect(ws.dialogs.message).toMatchObject({ isFailure: true, text: expect.stringContaining('Jeton') })
      ws.dialogs.dismiss()
    }
    expect(names()).not.toContain('requestSend')
    expect(names()).not.toContain('docSave')
  })

  test('enregistrer range la valeur tapée, même si rien d’autre n’a changé', async () => {
    const { ws, doc, names } = await openWith([put], { docSave: ({ revision }: { revision: number }) => request('put', { revision }) })
    await saveActive(ws)
    expect(names()).not.toContain('docSave')
    const save = vi.fn(async () => ws.documents.editValue<RequestFile>(doc, (file) => ({ ...file, http: { ...file.http, url: '{{token}}' } })))
    const held = type(ws, { doc: doc.id, save })
    await saveActive(ws)
    expect(save).toHaveBeenCalledOnce()
    expect(held.value).toBeNull()
    expect(names()).toContain('docSave')
  })

  test('refusée et sans champ où la corriger, elle est abandonnée, dite, et n’arrête plus rien', async () => {
    const { ws, doc, names } = await openWith([put])
    let isShown = true
    const held = type(ws, { doc: doc.id, isWanted: () => isShown })
    expect(await held.store()).toBe(false)
    expect(held.value).toBe('x')
    isShown = false
    await send(ws)
    expect(ws.dialogs.message).toMatchObject({ isFailure: true, text: expect.stringContaining('abandonnée') })
    expect(ws.unstored.size).toBe(0)
    expect(names()).toContain('requestSend')
  })

  describe('ce qui est abandonné se lit encore une fois le geste réussi', () => {
    const both = (done: string) => ({ isFailure: true, text: expect.stringMatching(new RegExp(`${done}.*abandonnée`.replaceAll(' ', '\\s'))) })
    async function losing(commands: Parameters<typeof openWith>[1] = {}) {
      const opened = await openWith([put], { docSave: ({ revision }: { revision: number }) => request('put', { revision }), ...commands })
      opened.ws.documents.editValue<RequestFile>(opened.doc, (file) => ({ ...file, http: { ...file.http, url: '/b' } }))
      type(opened.ws, { doc: opened.doc.id, isWanted: () => false })
      return opened
    }

    test('enregistrer : un seul message porte les deux, et reste ; le geste suivant ne le redit pas', async () => {
      vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout'], shouldAdvanceTime: true })
      const { ws, doc } = await losing()
      await saveActive(ws)
      expect(ws.dialogs.message).toMatchObject(both('« put » enregistrée'))
      await vi.advanceTimersByTimeAsync(10_000)
      expect(ws.dialogs.message).toMatchObject(both('« put » enregistrée'))
      ws.documents.editValue<RequestFile>(doc, (file) => ({ ...file, http: { ...file.http, url: '/c' } }))
      await saveActive(ws)
      expect(ws.dialogs.message).toMatchObject({ isFailure: false, text: expect.not.stringContaining('abandonnée') })
    })

    test('enregistrement refusé, ou autre valeur qui attend encore : la perte se dit avec', async () => {
      const refused = await losing({ docSave: () => Promise.reject(failure('ui.doc_stale')) })
      await saveActive(refused.ws)
      expect(refused.ws.dialogs.message).toMatchObject(both('.'))
      const waiting = await losing()
      type(waiting.ws, { doc: waiting.doc.id, spot: '/autre', label: 'Autre' })
      await saveActive(waiting.ws)
      expect(waiting.ws.dialogs.message).toMatchObject(both('« Autre »'))
      expect(waiting.names()).not.toContain('docSave')
    })

    test('après la question de réécriture, et en fermant l’onglet', async () => {
      const rewritten = await losing({ docSave: ({ rewrite, revision }: { rewrite: boolean; revision: number }) => (rewrite ? request('put', { revision }) : Promise.reject(failure('yaml.not_reproduced', { line: '3' }))) })
      const saving = saveActive(rewritten.ws)
      await reply(rewritten.ws, 'rewrite')
      await saving
      expect(rewritten.ws.dialogs.message).toMatchObject(both('« put » enregistrée'))
      const closed = await losing()
      const closing = closed.ws.close(closed.doc.id)
      await reply(closed.ws, 'save')
      expect(await closing).toBe(true)
      expect(closed.ws.dialogs.message).toMatchObject(both('« put » enregistrée'))
    })
  })

  test('fermer demande ; renoncer garde la valeur, accepter ferme sans rappeler le coffre', async () => {
    const save = vi.fn(() => Promise.reject(failure('secrets.no_key')))
    const { ws, doc } = await openWith([put])
    const held = type(ws, { doc: doc.id, save })
    const closing = ws.close(doc.id)
    const question = await reply(ws, 'cancel')
    expect(question).toMatchObject({ initial: 'cancel', text: expect.stringContaining('Jeton') })
    expect(await closing).toBe(false)
    expect(held.value).toBe('x')
    const again = closeCollection(ws, 'c')
    await reply(ws, 'drop')
    await again
    expect(ws.collections).toEqual([])
    expect(ws.unstored.size).toBe(0)
    await held.store()
    expect(save).toHaveBeenCalledTimes(2)
  })

  test('un champ quitté puis retrouvé pendant l’attente du coffre ne range pas sa valeur deux fois', async () => {
    const answer = pending<void>()
    const save = vi.fn(() => answer.promise)
    const { ws, doc } = await openWith([put])
    const storing = type(ws, { doc: doc.id, save }).store()
    const back = hold(ws, { doc: doc.id, spot: '/jeton', label: 'Jeton', save })
    expect(back.value).toBe('x')
    const sending = back.store()
    answer.resolve()
    expect(await Promise.all([storing, sending])).toEqual([true, true])
    expect(back.value).toBeNull()
    expect(save).toHaveBeenCalledOnce()
  })

  test('elle garde son onglet : un onglet temporaire se remplace sans question', async () => {
    const { ws } = await openWith([put], { docOpen: ({ path }: { path: string }) => request(path, { path }) })
    await ws.open('c', 'temporaire.yml', true)
    type(ws, { doc: 'temporaire.yml' })
    await ws.open('c', 'autre.yml', true)
    expect(ws.tabs.has('temporaire.yml')).toBe(true)
  })

  test('un envoi n’a pas lieu si le coffre refuse la valeur en cours de frappe', async () => {
    const { ws, doc, names } = await openWith([put])
    type(ws, { doc: doc.id })
    await send(ws)
    expect(names()).not.toContain('requestSend')
  })

  test('la valeur en attente d’un autre document ne bloque pas celui-ci', async () => {
    const { ws, names } = await openWith([put])
    type(ws, { doc: 'autre' })
    await send(ws)
    expect(names()).toContain('requestSend')
  })

  test('deux secrets rangés en même temps ont chacun leur nom', async () => {
    const stored: Array<string> = []
    const { ws, doc } = await openWith([put], {
      variablesList: () => stored.map((name) => ({ name })),
      variableSave: async ({ name }: { name: string }) => {
        await later(10)
        stored.push(name)
      },
    })
    await Promise.all(['AAA', 'BBB'].map((value) => storeSecret(ws, doc, { name: 'secret', value, field: '/x', place })))
    expect(stored).toEqual(['secret', 'secret_2'])
  })

  test('le nom d’une ligne décochée n’est pas libre : le coffre garde sa valeur', async () => {
    const tried: Array<string> = []
    const { ws, doc } = await openWith([put], {
      variableSave: ({ name }: { name: string }) => {
        tried.push(name)
        return name === 'token_2' ? undefined : Promise.reject(failure('ui.name_taken', { name }))
      },
    })
    const written: Array<string> = []
    await storeSecret(ws, doc, { name: 'token', value: 'x', field: '/x', place: (reference) => Boolean(written.push(reference)) })
    expect([tried, written]).toEqual([['token', 'token_2'], ['{{token_2}}']])
  })

  test('ce qui se tape pendant que le coffre répond prend la place de la valeur coupée, sous le même nom', async () => {
    const answers = [pending<void>(), pending<void>(), pending<void>()]
    const kept = new Map<string, string>()
    let i = 0
    const { ws, doc } = await openWith([put], {
      variablesList: () => [...kept.keys()].map((name) => ({ name })),
      variableSave: async ({ name, value }: { name: string; value: string }) => {
        await answers[i++]!.promise
        kept.set(name, value)
      },
    })
    const held = type(ws, { doc: doc.id, save: (value, again) => storeSecret(ws, doc, { name: 'token', value, field: '/x', place, again }) })
    held.set('abc')
    const storing = held.store()
    await vi.waitFor(() => expect(i).toBe(1))
    held.set('abcdef')
    answers[0]!.resolve()
    await vi.waitFor(() => expect(i).toBe(2))
    expect(held.value).toBe('abcdef')
    // Refusée cette fois, elle garde son nom pour la suivante.
    answers[1]!.reject(failure('secrets.busy'))
    expect(await storing).toBe(false)
    answers[2]!.resolve()
    expect(await held.store()).toBe(true)
    expect(held.value).toBeNull()
    expect([...kept]).toEqual([['token', 'abcdef']])
    // Une autre frappe, elle, prend un nom libre.
    held.set('neuve')
    answers.push(pending())
    answers[3]!.resolve()
    await held.store()
    expect([...kept.keys()]).toEqual(['token', 'token_2'])
  })

  test('champ vidé pendant que le coffre répond : le secret suivant ne remplace pas celui qui vient d’y entrer', async () => {
    const answer = pending<void>()
    const kept = new Map<string, string>()
    const { ws, doc, names } = await openWith([put], {
      variablesList: () => [...kept.keys()].map((name) => ({ name })),
      variableSave: async ({ name, value }: { name: string; value: string }) => {
        await answer.promise
        kept.set(name, value)
      },
    })
    const held = type(ws, { doc: doc.id, save: (value, again) => storeSecret(ws, doc, { name: 'token', value, field: '/x', place, again }) })
    const storing = held.store()
    await vi.waitFor(() => expect(names()).toContain('variableSave'))
    held.set(null)
    answer.resolve()
    expect(await storing).toBe(true)
    held.set('autre-secret')
    await held.store()
    expect([...kept]).toEqual([['token', 'x'], ['token_2', 'autre-secret']])
  })

  test('l’environnement changé entre-temps a peut-être une variable de ce nom : elle n’est pas remplacée', async () => {
    const { ws, doc } = await openWith([put], { variablesList: () => [{ name: 'token' }] })
    const stored = await storeSecret(ws, doc, { name: 'token', value: 'x', field: '/x', place, again: { target: PRODUCTION, name: 'token' } })
    expect(stored).toEqual({ target: collection.environment, name: 'token_2' })
  })

  test('un document ouvert en texte ne reçoit aucune variable : rien ne part au coffre, et rien n’est annoncé', async () => {
    const { ws, doc, names } = await openWith([put])
    ws.documents.edit(doc, { type: 'text', text: '' })
    for (const secret of [true, false])
      await expect(saveVariable(ws, doc, { target: null, name: 'id', value: '1', secret, field: null })).rejects.toMatchObject({ code: 'ui.variables.as_text' })
    expect(names()).not.toContain('variableSave')
    await saveVariable(ws, doc, { target: collection.environment, name: 'id', value: '1', secret: false, field: null })
    expect(names()).toContain('variableSave')
  })

  test('un champ disparu pendant l’attente : la valeur est au coffre, et l’écran dit sous quel nom', async () => {
    const { ws, doc } = await openWith([put])
    await storeSecret(ws, doc, { name: 'token', value: 'x', field: '/x', place: () => false })
    expect(ws.dialogs.message).toMatchObject({ isFailure: true, text: expect.stringContaining('token') })
  })

  test('sans la liste des noms, aucun n’est choisi au hasard', async () => {
    const { ws, doc, names } = await openWith([put], { variablesList: () => Promise.reject(failure('secrets.keyring')) })
    await expect(storeSecret(ws, doc, { name: 'token', value: 'x', field: '/x', place })).rejects.toMatchObject({ code: 'secrets.keyring' })
    expect(names()).not.toContain('variableSave')
  })
})

describe('arbre et collections', () => {
  const row = { collection: 'c', path: 'Clients', name: 'Clients', kind: 'folder', count: 2 } as TreeRow
  const three = [request('a'), request('b'), request('z', { path: 'Factures/z.yml' })]

  test('la corbeille n’emporte rien sans accord', async () => {
    const { ws, names } = await openWith(three)
    for (const choice of ['cancel', null]) {
      const trashing = trashItem(ws, row)
      await reply(ws, choice)
      expect(await trashing).toBe(false)
    }
    expect(names()).not.toContain('itemTrash')
    expect(ws.tabs.list).toHaveLength(3)
  })

  test('elle ferme aussi les onglets jamais lus, et n’oublie les secrets que si on le demande', async () => {
    const { ws, last } = await openWith(three)
    const trashing = trashItem(ws, row)
    await reply(ws, 'trash', true)
    expect(await trashing).toBe(true)
    expect(last('itemTrash')).toEqual({ collection: 'c', path: 'Clients', forgetSecrets: true })
    expect(ws.tabs.list.map((tab) => tab.doc)).toEqual(['z'])
  })

  test('fermer une collection ferme ses onglets, même jamais lus, et demande pour un brouillon', async () => {
    const { ws, names } = await openWith([request('a'), request('b', { state: 'draft' })])
    const closing = closeCollection(ws, 'c')
    const question = await reply(ws, 'cancel')
    await closing
    expect(question.title).toContain('b')
    expect(names()).not.toContain('collectionClose')
    const again = closeCollection(ws, 'c')
    await reply(ws, 'discard')
    await again
    expect(ws.tabs.list).toEqual([])
    expect(ws.collections).toEqual([])
  })

  test('un onglet rouvert pendant que sa collection se ferme part avec elle', async () => {
    const { ws } = await openWith([request('a')], {
      docOpen: () => request('b'),
      collectionClose: async () => expect(await ws.open('c', 'b.yml', false)).not.toBeNull(),
    })
    await closeCollection(ws, 'c')
    expect(ws.tabs.list).toEqual([])
    expect(ws.collections).toEqual([])
  })

  test('un dossier renommé reste déplié, ses sous-dossiers aussi, et rien d’autre ne change', async () => {
    const { ws } = await openWith(three, { itemRename: () => 'Personnes' })
    for (const path of ['', 'Clients', 'Clients/Anciens', 'Clients 2']) ws.layout.expanded.add(rowKey('c', path))
    ws.layout.expanded.add(rowKey('autre', 'Clients'))
    await renameItem(ws, row, 'Personnes')
    expect(new Set(ws.layout.expanded)).toEqual(new Set([rowKey('c', ''), rowKey('c', 'Personnes'), rowKey('c', 'Personnes/Anciens'), rowKey('c', 'Clients 2'), rowKey('autre', 'Clients')]))
  })

  test('un envoi passé se rouvre après un renommage, et jamais sous une autre requête', async () => {
    const { ws, last } = await openWith([request('a'), request('z', { path: 'Factures/z.yml' })], {
      itemRename: () => 'Personnes',
      docOpen: () => Promise.reject(failure('store.unreachable')),
    })
    await send(ws)
    await renameItem(ws, row, 'Personnes')
    await ws.discard('a')
    await reopen(ws, ws.sends.recent[0]!)
    expect(last('docOpen')).toEqual({ collection: 'c', path: 'Personnes/a.yml' })
    expect(ws.sends.of('z').shown).toBeNull()
  })

  test('rouvert dans un nouvel onglet, un envoi passé y est gardé par Rust', async () => {
    const { ws, last } = await openWith([request('a')], { docOpen: () => request('a2', { path: 'Clients/a.yml' }) })
    await send(ws)
    await ws.discard('a')
    await reopen(ws, ws.sends.recent[0]!)
    expect(ws.sends.of('a2').shown?.response).toBe('r')
    expect(last('responseReopen')).toEqual({ response: 'r', doc: 'a2' })
  })

  test('envoyée avant d’avoir un fichier, puis rangée et fermée, une requête rouvre encore ses envois', async () => {
    const { ws, last } = await openWith([request('a', { path: null, name: 'Sans titre' })], { docSaveAs: () => request('a', { path: 'Clients/Liste.yml', name: 'Liste' }) })
    await send(ws)
    expect(await ws.saveAs(ws.doc!, 'c', 'Clients', 'Liste')).toBeNull()
    await ws.discard('a')
    await reopen(ws, ws.sends.recent[0]!)
    expect(last('docOpen')).toEqual({ collection: 'c', path: 'Clients/Liste.yml' })
    expect(ws.sends.recent[0]!.name).toBe('Liste')
  })

  test('dossier renommé hors de l’application, puis rouvert : un envoi passé se rouvre dans sa nouvelle collection', async () => {
    const { ws, last } = await openWith([request('a')], { docOpen: () => request('a2', { collection: 'd', path: 'Clients/a.yml' }) })
    await send(ws)
    ws.documents.receive(request('a', { collection: 'd' }))
    await ws.discard('a')
    await reopen(ws, ws.sends.recent[0]!)
    expect(last('docOpen')).toEqual({ collection: 'd', path: 'Clients/a.yml' })
  })

  test('fichier disparu dont un autre élément a pris la place : son envoi passé ne se rouvre pas sous cet autre', async () => {
    const { ws } = await openWith([request('a')])
    await send(ws)
    ws.documents.receive(request('a', { path: null, state: 'deleted' }))
    await ws.discard('a')
    expect(ws.sends.recent).toEqual([])
  })
})

test('copier un texte sensible le dit au cœur', async () => {
  const { ws, last } = await openWith([put])
  await copy(ws, 'x', 'fait', true)
  expect(last('clipboardWrite')).toEqual({ text: 'x', sensitive: true })
  await copy(ws, 'x', 'fait')
  expect(last('clipboardWrite')).toEqual({ text: 'x', sensitive: false })
})

test('trois appuis rapides sur le zoom avancent de trois crans, dans les bornes', async () => {
  const { ws, last } = await openWith([put], { settingsSave: async ({ settings }: { settings: unknown }) => later(5).then(() => settings) })
  await Promise.all([zoom(ws, 1), zoom(ws, 1), zoom(ws, 1)])
  expect(ws.settings.zoom).toBe(130)
  expect(last('settingsSave')).toMatchObject({ settings: { zoom: 130 } })
  for (let i = 0; i < 12; i++) await zoom(ws, 1)
  expect(ws.settings.zoom).toBe(200)
  await zoom(ws, 0)
  expect(ws.settings.zoom).toBe(100)
})

test('une commande curl reprise en entier part ; sinon elle s’ouvre, dit ce qui manque, et attend', async () => {
  let lines: Array<unknown> = []
  const { ws } = await openWith([request('a')], { curlOpen: () => ({ doc: request('b', { collection: null, path: null }), lines }) })
  expect((await openCurl(ws, 'curl a'))?.isWhole).toBe(true)
  expect(ws.leftOut.get('b')).toBeUndefined()
  lines = [{ source: 'curl', request: true, status: 'degraded', target: null, renamed: false, reasons: [failure('import.curl_option', { option: '--proxy' })] }]
  expect((await openCurl(ws, 'curl a'))?.isWhole).toBe(false)
  expect(ws.leftOut.get('b')).toEqual([expect.stringContaining('--proxy')])
  await ws.close('b')
  expect(ws.leftOut.size).toBe(0)
})
