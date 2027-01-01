// Ranger l'arbre : ce qui part à Rust, et ce qui suit un élément déplacé ou renommé.

import { describe, expect, test, vi } from 'vitest'
import type { Doc, TreeNode } from '../api'
import { rowKey } from '../tree'
import { createCollection, createItem, cutItem, dropItem, pasteItem, pastePlace, renameItem, trashEnvironment } from './items'
import { collection, failure, openWith, PRODUCTION, request } from './testing'

vi.stubGlobal('document', { querySelector: () => null })

const node = (path: string, method = 'GET'): TreeNode => {
  const isFolder = !path.endsWith('.yml')
  return { path, depth: path.split('/').length, name: path.split('/').at(-1)!.replace('.yml', ''), kind: isFolder ? 'folder' : 'http', method: isFolder ? '' : method, address: '', failure: null }
}
const TREE = ['Clients', 'Clients/a.yml', 'Clients/b.yml', 'Factures', 'Factures/z.yml', 'Vide'].map((path) => node(path))

async function withTree(docs: Array<Doc> = [], commands: Parameters<typeof openWith>[1] = {}) {
  const opened = await openWith(docs, { collectionTree: () => TREE, itemMove: ({ path, parent }: { path: string; parent: string }) => [parent, path.split('/').at(-1)].filter(Boolean).join('/'), ...commands })
  await opened.ws.loadTree('c')
  const row = (path: string) => {
    const found = opened.ws.rows.find((other) => other.key === rowKey('c', path))!
    return { ...found, expanded: found.kind === 'folder' || found.kind === 'collection' ? true : null }
  }
  return { ...opened, row }
}

test('une collection créée est dans l’arbre dès le retour, même si l’événement de Rust arrive après', async () => {
  const made = { ...collection, id: 'neuve', name: 'Paiements' }
  const { ws, emit } = await openWith([], { collectionCreate: () => made })
  const creating = createCollection(ws)
  ws.dialogs.answer('ok', 'Paiements')
  expect(await creating).toBe(made)
  expect(ws.rows.map(({ key }) => key)).toContain(rowKey('neuve', ''))
  emit({ type: 'collectionChanged', collection: made })
  expect(ws.collections.filter(({ id }) => id === 'neuve')).toHaveLength(1)
})

describe('couper et coller', () => {
  test('dans un dossier, à la fin ; après une requête, juste après elle', async () => {
    const { ws, row, last } = await withTree()
    cutItem(ws, row('Factures/z.yml'))
    await pasteItem(ws, row('Clients'))
    expect(last('itemMove')).toEqual({ collection: 'c', path: 'Factures/z.yml', parent: 'Clients', after: 'Clients/b.yml' })
    expect(ws.cut).toBeNull()
    cutItem(ws, row('Factures/z.yml'))
    await pasteItem(ws, row('Clients/a.yml'))
    expect(last('itemMove')).toMatchObject({ parent: 'Clients', after: 'Clients/a.yml' })
  })

  test('un dossier ne va pas dans lui-même : rien ne part, la raison se lit, et il reste coupé', async () => {
    const { ws, row, names } = await withTree()
    cutItem(ws, row('Clients'))
    expect(await pasteItem(ws, row('Clients/a.yml'))).toBeNull()
    expect(names()).not.toContain('itemMove')
    expect(ws.dialogs.message).toMatchObject({ isFailure: true, text: expect.stringContaining('dans lui-même') })
    expect(ws.cut?.path).toBe('Clients')
  })

  test('un échec de Rust le garde coupé', async () => {
    const { ws, row } = await withTree([], { itemMove: () => Promise.reject(failure('store.write', { path: 'x' })) })
    cutItem(ws, row('Factures/z.yml'))
    expect(await pasteItem(ws, row('Clients'))).toBeNull()
    expect(ws.cut).not.toBeNull()
  })

  test('renommé entre-temps, il se colle encore', async () => {
    const { ws, row } = await withTree([], { itemRename: () => 'Personnes' })
    cutItem(ws, row('Clients/a.yml'))
    await renameItem(ws, row('Clients'), 'Personnes')
    expect(ws.cut).toEqual({ collection: 'c', path: 'Personnes/a.yml' })
  })

  test('disparu de l’arbre, il n’a plus de place', async () => {
    const { ws, row } = await withTree()
    cutItem(ws, row('Vide'))
    ws.trees.set('c', TREE.slice(0, 3))
    expect(pastePlace(ws, row('Clients'))).toBeNull()
  })
})

test('un dossier déplacé reste déplié, et son nouveau dossier s’ouvre', async () => {
  const { ws, row } = await withTree()
  ws.layout.expanded.add(rowKey('c', 'Clients'))
  expect(await dropItem(ws, row('Clients'), { parent: 'Factures', after: null })).toBe('Factures/Clients')
  expect(new Set(ws.layout.expanded)).toEqual(new Set(['Factures', 'Factures/Clients', ''].map((path) => rowKey('c', path))))
})

test('l’onglet, le chemin et les homonymes suivent ce que Rust annonce, documents jamais lus compris', async () => {
  const [a, z] = [request('a', { name: 'Lister' }), request('z', { path: 'Factures/z.yml', name: 'Lister' })]
  const { ws, emit } = await withTree([a, z])
  const place = () => ws.tabs.list.map((tab) => ws.crumbs(tab).join(' / '))
  expect(place()).toEqual(['Boutique / Clients / Lister', 'Boutique / Factures / Lister'])
  emit({ type: 'docChanged', doc: { ...z, path: 'Clients/z.yml' } })
  await vi.waitFor(() => expect(place()).toEqual(['Boutique / Clients / Lister', 'Boutique / Clients / Lister']))
})

test('la corbeille d’un environnement dit ce qu’il emporte, et ferme son onglet', async () => {
  const environment = request('e', { path: PRODUCTION, kind: 'environment', name: 'Production', content: { type: 'value', value: { name: 'Production' } } })
  const { ws, last } = await withTree([environment])
  const trashing = trashEnvironment(ws, { collection: 'c', path: PRODUCTION, name: 'Production' })
  await vi.waitFor(() => expect(ws.dialogs.question?.text).toContain('n’auront plus ses variables'))
  ws.dialogs.answer('trash', '', true)
  expect(await trashing).toBe(true)
  expect(last('itemTrash')).toEqual({ collection: 'c', path: PRODUCTION, forgetSecrets: true })
  expect(ws.tabs.list).toEqual([])
})

test('l’environnement où revenir garde sa place une fois renommé', async () => {
  const { ws } = await withTree([], { itemRename: () => 'environments/Tests.yml' })
  ws.previousEnvironment.set('c', 'environments/Recette.yml')
  await renameItem(ws, { collection: 'c', path: 'environments/Recette.yml', name: 'Recette' }, 'Tests')
  expect(ws.previousEnvironment.get('c')).toBe('environments/Tests.yml')
})

test('deux environnements ne portent pas le même nom : il se refuse à son champ, vide ou déjà pris', async () => {
  const { ws, names } = await withTree([], { itemCreate: () => null })
  const creating = createItem(ws, 'c', '', 'environment')
  await vi.waitFor(() => expect(ws.dialogs.question).not.toBeNull())
  const { check } = ws.dialogs.question!.input!
  expect(check!('')).toBe('Donnez un nom.')
  expect(check!('recette')).toContain('«\u00a0Recette\u00a0» existe déjà')
  expect(check!('Tests')).toBe('')
  ws.dialogs.answer(null)
  await creating
  expect(await renameItem(ws, { collection: 'c', path: 'environments/Recette.yml', name: 'Recette' }, 'production')).toBeNull()
  expect(ws.dialogs.message).toMatchObject({ isFailure: true, text: expect.stringContaining('«\u00a0Production\u00a0» existe déjà') })
  expect(names()).not.toContain('itemRename')
})

test('changer seulement la casse de son propre nom reste permis ; deux requêtes homonymes aussi', async () => {
  const { ws, last } = await withTree([], { itemRename: () => 'environments/RECETTE.yml' })
  await renameItem(ws, { collection: 'c', path: 'environments/Recette.yml', name: 'Recette' }, 'RECETTE')
  expect(last('itemRename')).toMatchObject({ name: 'RECETTE' })
  const creating = createItem(ws, 'c', 'Clients', 'request')
  await vi.waitFor(() => expect(ws.dialogs.question).not.toBeNull())
  expect(ws.dialogs.question!.input!.check!('Recette')).toBe('')
  ws.dialogs.answer(null)
  await creating
})
