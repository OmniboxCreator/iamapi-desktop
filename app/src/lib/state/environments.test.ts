// Une variable passe au coffre, ou en sort : jamais perdue, jamais écrite à la place d'une autre.

import { describe, expect, test, vi } from 'vitest'
import type { Doc, EnvironmentFile, FileVariable, RequestFile, Variable } from '../api'
import { saveVariable, secretsHeldBack, targetFor } from './actions'
import { makePlain, makeSecret, storeClearValue } from './environments'
import { collection, failure, openWith, pending, PRODUCTION, request } from './testing'

type Opened = Awaited<ReturnType<typeof openWith>>
const environment = (variables: Array<FileVariable>, more: Partial<Doc> = {}): Doc =>
  request('e', { path: PRODUCTION, kind: 'environment', name: 'Production', content: { type: 'value', value: { name: 'Production', variables } }, ...more })
const variablesOf = ({ doc }: Opened) => (doc.value as EnvironmentFile).variables!
/** Secret tel que Rust le liste. `path` : niveau qui l'emporte, `null` pour le document affiché. */
const listed = (name: string, path: string | null, missing = false): Variable => ({ name, value: null, written: null, secret: true, missing, origin: { level: 'environment', name: '', path }, shadows: [] })
async function reply({ ws }: Opened, choice: string) {
  await vi.waitFor(() => expect(ws.dialogs.question).not.toBeNull())
  ws.dialogs.answer(choice)
}

test('vers le coffre : la valeur part avec la cible `null`, le fichier ne garde que la déclaration', async () => {
  const opened = await openWith([environment([{ name: 'cle', value: 'abc', description: 'x' }])])
  const making = makeSecret(opened.ws, opened.doc, variablesOf(opened)[0]!)
  await reply(opened, 'store')
  await making
  expect(opened.last('variableSave')).toEqual({ doc: 'e', target: null, name: 'cle', value: 'abc', secret: true, field: null })
  expect(variablesOf(opened)).toEqual([{ name: 'cle', secret: true, description: 'x' }])
  expect(opened.doc.isModified).toBe(true)
})

test.each([
  ['le coffre refuse', { variableSave: () => Promise.reject(failure('secrets.damaged', { path: 'x' })) }, 'store'],
  ['l’utilisateur renonce', {}, 'cancel'],
])('%s : la valeur reste où elle était', async (_, commands, choice) => {
  const opened = await openWith([environment([{ name: 'cle', value: 'abc' }])], commands)
  const making = makeSecret(opened.ws, opened.doc, variablesOf(opened)[0]!)
  await reply(opened, choice)
  await making
  expect(variablesOf(opened)).toEqual([{ name: 'cle', value: 'abc' }])
  expect(opened.doc.isModified).toBe(false)
})

test('une ligne déplacée pendant l’attente du coffre reçoit sa déclaration, pas sa voisine', async () => {
  const saving = pending<void>()
  const opened = await openWith([environment([{ name: 'cle', value: 'abc' }, { name: 'autre', value: 'x' }])], { variableSave: () => saving.promise })
  const { ws, doc } = opened
  const making = makeSecret(ws, doc, variablesOf(opened)[0]!)
  await reply(opened, 'store')
  await vi.waitFor(() => expect(opened.names()).toContain('variableSave'))
  ws.documents.editValue<EnvironmentFile>(doc, (file) => ({ ...file, variables: file.variables!.toReversed() }))
  saving.resolve()
  await making
  expect(variablesOf(opened)).toEqual([{ name: 'autre', value: 'x' }, { name: 'cle', secret: true }])
})

test('le fichier relu pendant l’attente : la ligne est retrouvée à son nouveau rang ; changée, l’écran dit où est la valeur', async () => {
  const mask = (at: number) => `{{$masked:/variables/${at}/value}}`
  const clear = (at: number): FileVariable => ({ name: 'cle', secret: true, value: mask(at) })
  for (const [after, expected, said] of [
    [[{ name: 'neuve', value: 'x' }, clear(1)], [{ name: 'neuve', value: 'x' }, { name: 'cle', secret: true }], false],
    [[{ name: 'autre', secret: true, value: mask(0) }], [{ name: 'autre', secret: true, value: mask(0) }], true],
  ] as Array<[Array<FileVariable>, Array<FileVariable>, boolean]>) {
    const saving = pending<void>()
    const opened = await openWith([environment([clear(0)])], { secretReveal: () => 'abc', variableSave: () => saving.promise })
    const { ws, doc } = opened
    const storing = storeClearValue(ws, doc, variablesOf(opened)[0]!, mask(0))
    await vi.waitFor(() => expect(opened.names()).toContain('variableSave'))
    ws.documents.receive(environment(after, { revision: 5, base: '2' }))
    saving.resolve()
    await storing
    expect(variablesOf(opened)).toEqual(expected)
    expect(ws.dialogs.message?.isFailure).toBe(said)
    expect(ws.dialogs.message?.text).toContain('cle')
  }
})

test('sans nom, ou citant d’autres variables, elle n’y va pas ; sans valeur, elle se déclare sans question', async () => {
  const opened = await openWith([environment([{ value: 'abc' }, { name: 'url', value: '{{host}}/x' }, { name: 'vide', value: '' }])])
  for (const variable of variablesOf(opened)) await makeSecret(opened.ws, opened.doc, variable)
  expect(opened.names()).not.toContain('variableSave')
  expect(variablesOf(opened)).toEqual([{ value: 'abc' }, { name: 'url', value: '{{host}}/x' }, { name: 'vide', secret: true }])
})

test('hors du coffre : demandé, relu, et rien n’y est effacé', async () => {
  const opened = await openWith([environment([{ name: 'port', secret: true, type: 'number' }])], { secretReveal: () => '8443', variablesList: () => [listed('port', null)] })
  const making = makePlain(opened.ws, opened.doc, variablesOf(opened)[0]!)
  await reply(opened, 'write')
  await making
  expect(variablesOf(opened)).toEqual([{ name: 'port', value: { type: 'number', data: '8443' } }])
  expect(opened.names()).not.toContain('secretForget')
})

test('une valeur en clair passe au coffre sans se montrer, et quitte le fichier', async () => {
  const mask = '{{$masked:/variables/0/value}}'
  const opened = await openWith([environment([{ name: 'jeton', secret: true, value: mask }])], { secretReveal: () => 'en-clair' })
  await storeClearValue(opened.ws, opened.doc, variablesOf(opened)[0]!, '$masked:/variables/0/value')
  expect(opened.last('secretReveal')).toEqual({ doc: 'e', name: '$masked:/variables/0/value' })
  expect(opened.last('variableSave')).toMatchObject({ name: 'jeton', value: 'en-clair', secret: true })
  expect(variablesOf(opened)).toEqual([{ name: 'jeton', secret: true }])
})

test('le document affiché se désigne par `null`, même s’il est l’environnement actif', async () => {
  const opened = await openWith([environment([], { path: collection.environment })])
  const { ws, doc } = opened
  expect(targetFor(ws, doc, null)).toBeNull()
  await saveVariable(ws, doc, { target: collection.environment, name: 'cle', value: 'x', secret: true, field: null })
  expect(opened.last('variableSave')).toMatchObject({ target: null })
  expect(variablesOf(opened)).toEqual([{ name: 'cle', secret: true }])
})

test('remplir une variable déjà déclarée garde son type et ses champs', async () => {
  const { ws, doc } = await openWith([request('a', {}, {})])
  ws.documents.editValue<RequestFile>(doc, (file) => ({ ...file, runtime: { variables: [{ name: 'n', value: { type: 'number', data: '1' }, description: 'd' }] } }))
  await saveVariable(ws, doc, { target: null, name: 'n', value: '2', secret: false, field: null })
  expect((doc.value as RequestFile).runtime?.variables).toEqual([{ name: 'n', value: { type: 'number', data: '2' }, description: 'd' }])
})

describe('variantes : seule la valeur choisie va au coffre', () => {
  const region = { name: 'region', value: [{ title: 'Paris', selected: true, value: 'eu-west-3' }, { title: 'Francfort', value: 'eu-central-1' }, { value: 'eu-north-1' }] }

  test('les autres sont nommées, et Entrée n’en perd aucune', async () => {
    const opened = await openWith([environment([region])])
    const making = makeSecret(opened.ws, opened.doc, variablesOf(opened)[0]!)
    await vi.waitFor(() => expect(opened.ws.dialogs.question).not.toBeNull())
    const { question } = opened.ws.dialogs
    expect(question).toMatchObject({ initial: 'cancel', warning: 'alert', text: expect.stringMatching(/Francfort et la ligne 3/) })
    expect(question!.text).not.toContain('Paris')
    expect(question!.choices.find(({ id }) => id === 'store')?.keys).toBeUndefined()
    await reply(opened, 'cancel')
    await making
    expect(variablesOf(opened)).toEqual([region])
    expect(opened.names()).not.toContain('variableSave')
  })

  test('demandé aussi quand la choisie est vide : rien ne va au coffre, mais les autres seraient perdues', async () => {
    const empty = { name: 'region', value: [{ title: 'Paris', selected: true, value: '' }, { title: 'Francfort', value: 'eu-central-1' }] }
    const opened = await openWith([environment([empty])])
    const making = makeSecret(opened.ws, opened.doc, variablesOf(opened)[0]!)
    await vi.waitFor(() => expect(opened.ws.dialogs.question?.text).toContain('Francfort'))
    await reply(opened, 'store')
    await making
    expect(opened.names()).not.toContain('variableSave')
    expect(variablesOf(opened)).toEqual([{ name: 'region', secret: true }])
  })
})

describe('deux lignes du même nom : seule celle qui sert change', () => {
  const save = (opened: Opened, args: { name: string; value: string; secret: boolean; isDeclared?: boolean }) => saveVariable(opened.ws, opened.doc, { target: null, field: null, ...args })
  const off = { name: 'id', value: '9999-autre-client', disabled: true }

  test('la valeur gardée dans une ligne décochée reste', async () => {
    const opened = await openWith([environment([{ name: 'id', value: '4182' }, off])])
    await save(opened, { name: 'id', value: '5000', secret: false })
    expect(variablesOf(opened)).toEqual([{ name: 'id', value: '5000' }, off])
  })

  test('décochée et seule de son nom, elle ne servirait pas : une autre ligne naît', async () => {
    const opened = await openWith([environment([off])])
    await save(opened, { name: 'id', value: '5000', secret: false })
    expect(variablesOf(opened)).toEqual([off, { name: 'id', value: '5000' }])
  })

  test('un secret ne prend pas la valeur en clair de sa voisine, active ou non', async () => {
    const lines = [{ name: 'port', value: '8443' }, { name: 'port', secret: true }, { name: 'port', value: 'ancien', disabled: true }]
    const opened = await openWith([environment(lines)])
    await save(opened, { name: 'port', value: 'x', secret: true })
    expect(opened.last('variableSave')).toMatchObject({ name: 'port', value: 'x', target: null })
    expect(variablesOf(opened)).toEqual(lines)
  })

  test('« Remplacer » sur la ligne décochée d’un secret : sa valeur seule change, au coffre', async () => {
    const lines = [{ name: 'cle', value: 'publique' }, { name: 'cle', secret: true, disabled: true }]
    const opened = await openWith([environment(lines)])
    await save(opened, { name: 'cle', value: 'x', secret: true, isDeclared: true })
    expect(opened.last('variableSave')).toMatchObject({ name: 'cle', value: 'x' })
    expect(variablesOf(opened)).toEqual(lines)
  })
})

test('le coffre n’a qu’une valeur par nom : une ligne n’y écrase pas celle d’une autre, et dit pourquoi', async () => {
  const lines = [{ name: 'cle', secret: true }, { name: 'cle', value: 'ancienne', disabled: true }]
  const opened = await openWith([environment(lines)])
  await makeSecret(opened.ws, opened.doc, variablesOf(opened)[1]!)
  const clear = [{ name: 'cle', secret: true }, { name: 'cle', secret: true, value: '{{$masked:/variables/1/value}}', disabled: true }]
  const masked = await openWith([environment(clear)], { secretReveal: () => 'ancienne' })
  await storeClearValue(masked.ws, masked.doc, variablesOf(masked)[1]!, '$masked:/variables/1/value')
  for (const { ws, names } of [opened, masked]) {
    expect(names()).not.toContain('variableSave')
    expect(ws.dialogs.question).toBeNull()
    expect(ws.dialogs.message).toMatchObject({ isFailure: true, text: expect.stringContaining('une valeur par nom') })
  }
  expect([variablesOf(opened), variablesOf(masked)]).toEqual([lines, clear])
})

describe('un secret qu’un autre niveau remplace ne s’écrit pas en clair à la place du sien', () => {
  const cle = [environment([{ name: 'cle', secret: true }])]
  const refused = (opened: Opened) => {
    expect(opened.names()).not.toContain('secretReveal')
    expect(variablesOf(opened)).toEqual([{ name: 'cle', secret: true }])
    expect(opened.ws.dialogs.message?.isFailure).toBe(true)
  }

  test('remplacé dès le départ : rien n’est demandé', async () => {
    const opened = await openWith(cle, { secretReveal: () => 'valeur d’un autre', variablesList: () => [listed('cle', 'environments/Recette.yml')] })
    await makePlain(opened.ws, opened.doc, variablesOf(opened)[0]!)
    expect(opened.ws.dialogs.question).toBeNull()
    refused(opened)
  })

  test('remplacé pendant la question : relu avant de lire la valeur', async () => {
    const world = { path: null as string | null }
    const opened = await openWith(cle, { secretReveal: () => 'valeur d’un autre', variablesList: () => [listed('cle', world.path)] })
    const making = makePlain(opened.ws, opened.doc, variablesOf(opened)[0]!)
    await vi.waitFor(() => expect(opened.ws.dialogs.question).not.toBeNull())
    world.path = 'environments/Recette.yml'
    await reply(opened, 'write')
    await making
    refused(opened)
  })

  test('variables illisibles : le geste est refusé', async () => {
    const opened = await openWith(cle, { secretReveal: () => 'valeur d’un autre', variablesList: () => Promise.reject(failure('ui.internal')) })
    await makePlain(opened.ws, opened.doc, variablesOf(opened)[0]!)
    expect(opened.ws.dialogs.question).toBeNull()
    refused(opened)
  })

  test('sans valeur à coup sûr, il redevient un texte vide ; coffre fermé, on ne le sait pas', async () => {
    const opened = await openWith(cle, { secretReveal: () => 'x', variablesList: () => [listed('cle', null, true)] })
    opened.emit({ type: 'vaultChanged', vault: { type: 'locked' } })
    const making = makePlain(opened.ws, opened.doc, variablesOf(opened)[0]!)
    await reply(opened, 'cancel')
    await making
    expect(variablesOf(opened)).toEqual([{ name: 'cle', secret: true }])
    opened.emit({ type: 'vaultChanged', vault: { type: 'ready' } })
    await makePlain(opened.ws, opened.doc, variablesOf(opened)[0]!)
    expect(variablesOf(opened)).toEqual([{ name: 'cle', value: '' }])
  })
})

test('un coffre que l’on n’a pas pu lire ne fait pas dire « sans valeur »', async () => {
  const { ws, doc, emit } = await openWith([request('a')])
  const unavailable = (canCreate: boolean) => ({ type: 'unavailable' as const, failure: failure('secrets.keyring'), canCreate })
  const said = (vault: typeof ws.vault) => {
    emit({ type: 'vaultChanged', vault })
    return secretsHeldBack(ws, doc)
  }
  expect(said({ type: 'locked' })).toBe('Coffre verrouillé')
  expect(said({ type: 'opening' })).toBe('Coffre en cours d’ouverture')
  expect(said(unavailable(false))).toBe('Coffre indisponible')
  // Aucun coffre sur ce poste : rien n'y a jamais été gardé.
  expect(said(unavailable(true))).toBeNull()
  expect(said({ type: 'ready' })).toBeNull()
})
