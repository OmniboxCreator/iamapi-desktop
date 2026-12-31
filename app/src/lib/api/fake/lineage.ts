// Ce dont un document hérite, dans le faux cœur : dossiers, environnement et ses parents, collection.

import { placeOf, readAt } from '../../places'
import type { EnvironmentFile, FileVariable, ParentFile, RequestFile } from '../index'
import type { Origin, RelPath } from '../types'
import type { FakeCollection, Item } from './data'
import { nameOf, type Open, type World } from './documents'
import type { Chain } from './preview'
import { Scopes } from './render'
import { failure } from './text'

const stemOf = (item: Item) => item.segment.replace(/^environments\/|\.yml$/g, '')
export const parentsOf = ({ extends: names }: EnvironmentFile): Array<string> => (names === undefined ? [] : [names].flat().map(String))

/** L'environnement, puis ses parents, du plus fort au plus faible : le dernier cité l'emporte. */
function lineage(world: World, collection: FakeCollection, chosen: Item, open: Array<Item> = []): Array<Item> {
  if (open.includes(chosen)) throw failure('run.environment_cycle', { names: [...open.slice(open.indexOf(chosen)), chosen].map(stemOf).join(' → ') })
  const parents = parentsOf(world.current(chosen)).map((name) => {
    const found = collection.environments.find((other) => stemOf(other) === name)
    if (!found) throw failure('run.environment_parent', { child: stemOf(chosen), name })
    return found
  })
  return [...new Set([chosen, ...parents.toReversed().flatMap((parent) => lineage(world, collection, parent, [...open, chosen]))])]
}

/** Dossiers qui mènent au document, lui-même mis à part, du plus proche au plus lointain. */
function foldersOf(world: World, open: Open): Array<{ origin: Origin; item: Item }> {
  const path = world.pathOf(open)
  if (!open.collection || !path || open.kind === 'environment') return []
  const trail = world.trail(open.collection, path).slice(1, -1)
  return trail.map((item, i) => ({ item, origin: { level: 'folder' as const, name: nameOf(item), path: path.split('/').slice(0, i + 1).join('/') } })).reverse()
}

/** Portées, de la plus forte à la plus faible. Les siennes portent un chemin `null` ; la collection reste derrière l'environnement. */
export function scopesOf(world: World, open: Open): Scopes {
  const { collection, kind } = open
  const scope = (origin: Origin, path: string, variables: unknown) => ({
    origin,
    variables: (Array.isArray(variables) ? variables : []) as Array<FileVariable>,
    secret: (name: string) => world.secret(collection, path, name),
  })
  const inFile = (item: Item) => (world.current(item) as ParentFile).request?.variables
  const own = scope({ level: kind, name: '', path: null }, world.ownKey(open), readAt(world.current(open.item, open), placeOf(kind, 'variables')))
  const global = scope({ level: 'global', name: '', path: null }, '', world.globals)
  const session = scope({ level: 'session', name: '', path: null }, '', world.session.get(collection?.id ?? '') ?? [])
  if (!collection) return new Scopes([own, global])
  const chosen = kind === 'environment' ? open.item : collection.environments.find((item) => item.segment === collection.environment)
  const environments = (chosen ? lineage(world, collection, chosen) : [])
    .filter((item) => item !== open.item)
    .map((item) => scope({ level: 'environment', name: nameOf(item), path: item.segment }, item.segment, (world.current(item) as EnvironmentFile).variables))
  if (kind === 'collection') return new Scopes([session, ...environments, own, global])
  const folders = foldersOf(world, open).map(({ origin, item }) => scope(origin, origin.path!, inFile(item)))
  return new Scopes([session, own, ...folders, ...environments, scope({ level: 'collection', name: nameOf(collection.item), path: '' }, '', inFile(collection.item)), global])
}

/** Dossier ou collection : la chaîne d'une requête posée là, qui hérite de tout. */
export function chainOf(world: World, open: Open): Chain {
  const { collection, item, kind } = open
  const root: Array<{ origin: Origin; item: Item }> = collection ? [{ origin: { level: 'collection', name: nameOf(collection.item), path: '' as RelPath }, item: collection.item }] : []
  const parents = [...foldersOf(world, open), ...(kind === 'collection' ? [] : root)].map((parent) => ({ origin: parent.origin, file: world.current(parent.item) as ParentFile }))
  if (kind !== 'request') {
    const own = { origin: { level: kind, name: '', path: null }, file: world.current(item, open) as ParentFile }
    return { request: { http: { auth: 'inherit' } }, parents: [own, ...parents] }
  }
  return { request: world.current(item, open) as RequestFile, parents }
}
