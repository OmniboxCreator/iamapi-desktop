import { describe, expect, test } from 'vitest'
import type { Collection, TreeNode } from './api'
import { allRows, dropOn, inAddress, neighborMove, rowKey, visibleRows } from './tree'

const collection = (id: string, name: string): Collection => ({
  id,
  scripts: 'off',
  name,
  root: `/tmp/${id}`,
  allowedFiles: [],
  allowedCertificates: [],
  state: { type: 'ready' },
  environments: [],
  environment: null,
})
const node = (path: string, method = ''): TreeNode => ({
  path,
  depth: path.split('/').length,
  name: path.split('/').at(-1)!,
  kind: method ? 'http' : 'folder',
  method,
  address: method ? `{{host}}/${path.toLowerCase()}/4182` : '',
  failure: null,
})
const rows = allRows([
  { collection: collection('a', 'Boutique'), nodes: [node('Clients'), node('Clients/Créer', 'POST'), node('Clients/Lister', 'GET'), node('Factures'), node('Factures/Lister', 'GET')] },
  { collection: collection('b', 'Supervision'), nodes: [node('Santé', 'GET')] },
])
const all = new Set(rows.map((row) => row.key))
const names = (expanded: Set<string>, filter = '') => visibleRows(rows, expanded, filter).map((row) => row.name)

test('un dossier compte ses requêtes à tous les niveaux', () => {
  expect(rows.filter((row) => row.count).map((row) => [row.name, row.count])).toEqual([
    ['Boutique', 3],
    ['Clients', 2],
    ['Factures', 1],
    ['Supervision', 1],
  ])
})

test('une page et un script seul ne comptent pas comme des requêtes', () => {
  const nodes = [node('Lister', 'GET'), { ...node('Tableau'), kind: 'app' as const }, { ...node('Outils'), kind: 'script' as const }]
  expect(allRows([{ collection: collection('a', 'Boutique'), nodes }])[0]!.count).toBe(1)
})

test('un dossier replié cache son contenu, rang et fratrie restent justes', () => {
  expect(names(new Set())).toEqual(['Boutique', 'Supervision'])
  const visible = visibleRows(rows, new Set([rowKey('a', '')]), '')
  expect(visible.map((row) => [row.name, row.level, row.position, row.siblings.count, row.expanded])).toEqual([
    ['Boutique', 1, 1, 2, true],
    ['Clients', 2, 1, 2, false],
    ['Factures', 2, 2, 2, false],
    ['Supervision', 1, 2, 2, false],
  ])
})

describe('filtre', () => {
  test('garde les parents, sans tenir compte des accents ni des dossiers repliés', () => {
    expect(names(new Set(), 'creer')).toEqual(['Boutique', 'Clients', 'Créer'])
    expect(names(new Set(), 'sante')).toEqual(['Supervision', 'Santé'])
  })
  test('un dossier trouvé garde tout son contenu', () => {
    expect(names(new Set(), 'clients')).toEqual(['Boutique', 'Clients', 'Créer', 'Lister'])
  })
  test('cherche aussi par méthode, et peut ne rien trouver', () => {
    expect(names(all, 'post')).toEqual(['Boutique', 'Clients', 'Créer'])
    expect(names(all, 'zzz')).toEqual([])
  })
})

test('cherche aussi par adresse, et montre le morceau trouvé quand elle seule correspond', () => {
  expect(names(all, 'sante/4182')).toEqual(['Supervision', 'Santé'])
  const found = (method: string, name: string, address: string, wanted: string) => inAddress({ method, name, address }, wanted)?.join('|') ?? null
  expect(found('PUT', 'Modifier un client', '{{host}}/clients/4182', '4182')).toBe('…ts/|4182|')
  expect(found('GET', 'Tous', '{{host}}/clients?page=1', 'cli')).toBe('/|cli|ents?page=1')
  expect(found('GET', 'Tous', '{{host}}/clients', 'host')).toBe('{{|host|}}/clients')
  expect(found('GET', 'Clients', '{{host}}/clients', 'client')).toBeNull()
  expect(found('GET', 'Tous', '{{host}}/x', '')).toBeNull()
})

test('déplacer d’un cran parmi les voisins de même sorte', () => {
  const find = (path: string) => rows.find((row) => row.path === path)!
  expect(neighborMove(rows, find('Clients/Lister'), -1)).toEqual({ after: null, position: 1, total: 2 })
  expect(neighborMove(rows, find('Clients/Créer'), 1)).toEqual({ after: 'Clients/Lister', position: 2, total: 2 })
  expect(neighborMove(rows, find('Clients'), -1)).toBeNull()
  expect(neighborMove(rows, find('Factures/Lister'), 1)).toBeNull()
})

describe('lâcher ou coller un élément', () => {
  const tree = allRows([
    {
      collection: collection('a', 'Boutique'),
      nodes: [node('Clients'), node('Clients/Anciens'), node('Clients/Créer', 'POST'), node('Clients/Lister', 'GET'), node('Clients/Supprimer', 'DELETE'), node('Factures'), node('Factures/Lister', 'GET'), node('Vide'), node('Santé', 'GET')],
    },
    { collection: collection('b', 'Supervision'), nodes: [node('Mesures', 'GET')] },
  ])
  const find = (path: string, id = 'a') => tree.find((row) => row.path === path && row.collection === id)!
  const drop = (moved: string, target: string, share: number) => dropOn(tree, find(moved), find(target), share)
  const at = (parent: string, after: string | null) => expect.objectContaining({ parent, after })

  test('entre deux requêtes, dans leur dossier ou dans un autre', () => {
    expect(drop('Clients/Supprimer', 'Clients/Créer', 0.2)).toEqual({ parent: 'Clients', after: null, mark: 'before', on: rowKey('a', 'Clients/Créer') })
    expect(drop('Clients/Supprimer', 'Clients/Lister', 0.2)).toEqual(at('Clients', 'Clients/Créer'))
    expect(drop('Factures/Lister', 'Clients/Lister', 0.8)).toEqual({ parent: 'Clients', after: 'Clients/Lister', mark: 'after', on: rowKey('a', 'Clients/Lister') })
  })

  test('dans un dossier : à la fin de ses requêtes, même vide, et à la racine', () => {
    expect(drop('Factures/Lister', 'Clients', 0.1)).toEqual({ parent: 'Clients', after: 'Clients/Supprimer', mark: 'inside', on: rowKey('a', 'Clients') })
    expect(drop('Factures/Lister', 'Vide', 0.5)).toEqual(at('Vide', null))
    expect(drop('Factures/Lister', '', 0.5)).toEqual(at('', 'Santé'))
  })

  test('un dossier se range parmi les dossiers ; posé sur une requête, il va dans le dossier de celle-ci', () => {
    expect(drop('Vide', 'Clients', 0.1)).toEqual(at('', null))
    expect(drop('Clients', 'Factures', 0.9)).toEqual(at('', 'Factures'))
    expect(drop('Vide', 'Factures', 0.5)).toEqual({ parent: 'Factures', after: null, mark: 'inside', on: rowKey('a', 'Factures') })
    expect(drop('Vide', 'Clients/Lister', 0.9)).toEqual({ parent: 'Clients', after: 'Clients/Anciens', mark: 'inside', on: rowKey('a', 'Clients') })
    // Sous un dossier déplié vient son contenu : ce qui se lâche là y entre.
    expect(dropOn(tree, find('Vide'), { ...find('Factures'), expanded: true }, 0.9)).toEqual(at('Factures', null))
  })

  test('à sa place, rien ne change', () => {
    expect(drop('Clients/Créer', 'Clients/Créer', 0.9)).toBeNull()
    expect(drop('Clients/Créer', 'Clients/Lister', 0.2)).toBeNull()
    expect(drop('Clients/Lister', 'Clients/Créer', 0.8)).toBeNull()
    expect(drop('Clients/Lister', 'Clients', 0.5)).toBeNull()
    expect(drop('Vide', 'Santé', 0.5)).toBeNull()
  })

  test('jamais dans une autre collection, ni un dossier dans lui-même', () => {
    expect(dropOn(tree, find('Clients/Créer'), find('Mesures', 'b'), 0.5)).toEqual({ refused: 'ui.tree.other_collection' })
    for (const target of ['Clients/Anciens', 'Clients/Lister']) expect(drop('Clients', target, 0.5)).toEqual({ refused: 'ui.tree.into_itself' })
  })
})
