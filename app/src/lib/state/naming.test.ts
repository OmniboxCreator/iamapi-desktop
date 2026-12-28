import { expect, test, vi } from 'vitest'
import type { Variable } from '../api'
import { selectEnvironment } from './actions'
import { editVariable, isCut, isName, levelsOf, nameRefusal } from './naming'
import { failure, openWith, pending, PRODUCTION, request, settled } from './testing'

test('une sélection prend une variable entière, ou aucune', () => {
  expect(['https://{{host}}/a', 'abc', '{"a": 1}', '{{a}}{{b}}'].map(isCut)).toEqual([false, false, false, false])
  expect(['st}}/a', '{{ho', 'a{{b}}c}}'].map(isCut)).toEqual([true, true, true])
})

test('un nom qui se citera sans surprise', () => {
  expect(['ville', 'code_postal', 'région-2', '4182'].map(isName)).toEqual([true, true, true, true])
  // `$` ouvre les noms réservés, un point désigne un champ de la valeur.
  expect(['', 'deux mots', '$guid', 'compte.nom', 'a}}b'].map(isName)).toEqual([false, false, false, false, false])
})

test('niveaux du plus proche au plus général ; ouvert en texte, pas dans le document lui-même', async () => {
  const folder = (path: string) => ({ path, depth: 1, name: path, kind: 'folder', method: '', address: '', failure: null })
  const tree = [folder('Clients'), folder('Clients/Pro'), folder('ClientsBis')]
  const { ws, doc } = await openWith([request('a', { path: 'Clients/Pro/a.yml' })], { collectionTree: () => tree })
  await ws.loadTree('c')
  expect(levelsOf(ws, doc)).toEqual([null, 'Clients/Pro', 'Clients', 'environments/Recette.yml', ''])
  ws.documents.edit(doc, { type: 'text', text: '' })
  expect(levelsOf(ws, doc)[0]).toBe('Clients/Pro')
  const environment = await openWith([request('e', { path: PRODUCTION, kind: 'environment', content: { type: 'value', value: {} } })], {}, PRODUCTION)
  expect(levelsOf(environment.ws, environment.doc)).toEqual([null, ''])
  const alone = await openWith([request('s', { path: null, collection: null })])
  expect(levelsOf(alone.ws, alone.doc)).toEqual([null])
})

const host: Variable = { name: 'host', value: 'https://a', written: 'https://a', secret: false, missing: false, origin: { level: 'environment', name: 'Production', path: PRODUCTION }, shadows: [] }

test('modifier une variable pas encore relue attend sa vraie valeur : un champ vide l’effacerait', async () => {
  let answer: () => unknown = () => [host]
  const { ws } = await openWith([request('a')], { variablesList: () => answer() })
  const slow = pending<Array<Variable>>()
  answer = () => slow.promise
  void selectEnvironment(ws, PRODUCTION)
  await vi.waitFor(() => expect(ws.contexts.of('a').variables).toBeNull())
  const editing = editVariable(ws, 'host')
  await settled()
  expect(ws.naming).toBeNull()
  slow.resolve([host])
  await editing
  expect(ws.naming).toMatchObject({ kind: 'edit', name: 'host', variable: host, target: PRODUCTION })
})

test('une table d’avant un geste ne dit plus où écrire : elle se relit même si elle est là', async () => {
  const moved: Variable = { ...host, origin: { ...host.origin, name: 'Recette du client', path: 'environments/Recette du client.yml' } }
  let answer: () => unknown = () => [host]
  const { ws } = await openWith([request('a')], { variablesList: () => answer() })
  await vi.waitFor(() => expect(ws.contexts.of('a').variables).not.toBeNull())
  answer = () => [moved]
  await editVariable(ws, 'host')
  expect(ws.naming).toMatchObject({ kind: 'edit', name: 'host', variable: moved, target: 'environments/Recette du client.yml' })
})

test('illisibles : rien ne s’ouvre, la raison se dit ; une table d’avant ne sert pas à la place', async () => {
  let answer: () => unknown = () => [host]
  const { ws, doc } = await openWith([request('a')], { variablesList: () => answer() })
  await vi.waitFor(() => expect(ws.contexts.of('a').variables).not.toBeNull())
  answer = () => Promise.reject(failure('run.environment_cycle', { names: 'A → B → A' }))
  await ws.contexts.refresh(doc)
  await editVariable(ws, 'host')
  expect(ws.naming).toBeNull()
  expect(ws.dialogs.message).toMatchObject({ isFailure: true, text: expect.stringContaining('A → B → A') })
})

test('déclarée par un document ouvert en texte, elle s’y change à la main : rien ne s’ouvre, et c’est dit', async () => {
  const own: Variable = { ...host, name: 'id', origin: { level: 'request', name: 'a', path: null } }
  const { ws, doc } = await openWith([request('a')], { variablesList: () => [host, own] })
  await vi.waitFor(() => expect(ws.contexts.of('a').variables).not.toBeNull())
  ws.documents.edit(doc, { type: 'text', text: '' })
  await editVariable(ws, 'id')
  expect(ws.naming).toBeNull()
  expect(ws.dialogs.message).toMatchObject({ isFailure: true, text: expect.stringContaining('texte') })
  await editVariable(ws, 'host')
  expect(ws.naming).toMatchObject({ kind: 'edit', name: 'host' })
})

test('une variable déclarée nulle part se crée ; la liste d’un onglet quitté n’ouvre rien', async () => {
  const slow = pending<Array<Variable>>()
  let answer: () => unknown = () => []
  const { ws } = await openWith([request('a'), request('b')], { variablesList: () => answer() })
  await editVariable(ws, 'neuve')
  expect(ws.naming).toMatchObject({ name: 'neuve', variable: null, target: 'environments/Recette.yml' })
  ws.naming = null
  answer = () => slow.promise
  ws.contexts.invalidate()
  const editing = editVariable(ws, 'neuve')
  await ws.activate('b')
  slow.resolve([])
  await editing
  expect(ws.naming).toBeNull()
})

test('un nom déjà pris se refuse d’après une liste relue à l’instant ; illisible, rien ne se crée', async () => {
  let answer: () => unknown = () => []
  const { ws, doc } = await openWith([request('a')], { variablesList: () => answer() })
  expect(await nameRefusal(ws, doc, 'host')).toBe('')
  answer = () => [host]
  expect(await nameRefusal(ws, doc, 'host')).toContain('existe déjà')
  expect(await nameRefusal(ws, doc, 'deux mots')).toContain('sans espace')
  answer = () => Promise.reject(failure('ui.internal'))
  await expect(nameRefusal(ws, doc, 'autre')).rejects.toMatchObject({ code: 'ui.internal' })
})

test('une variable globale se modifie dans les réglages sans écrire dans le document', async () => {
  const value = { ...host, origin: { level: 'global', name: '', path: null } }
  const { ws, names } = await openWith([request('a')], { variablesList: () => [value] })
  await editVariable(ws, 'host')
  expect(ws.sheet).toEqual({ kind: 'settings', section: 'sending', field: 'globalVariables' })
  expect(ws.naming).toBeNull()
  expect(names()).not.toContain('variableSave')
})
