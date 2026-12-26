// Collections, éléments de l'arbre et documents.

import type { Commands, EnvironmentFile, ParentFile, RequestFile } from '../index'
import type { CollectionState, RelPath } from '../types'
import type { Core } from './core'
import { collections, type FakeCollection, item, type Item, secretKey } from './data'
import { BLANK, nameOf } from './documents'
import { parentsOf } from './lineage'
import { failure } from './text'

/** Chemin que désigne la portée d'un secret : `environment/Recette`, `folder/Clients`, `collection`. */
export const fileOf = (scope: string): RelPath => (scope.startsWith('environment/') ? `environments/${scope.slice('environment/'.length)}.yml` : scope.replace(/^collection$|^(folder|request)\//, ''))

function settle(core: Core, id: string, state: CollectionState) {
  const target = core.world.collection(id)
  target.state = state
  const collection = core.world.describe(target)
  core.world.emit({ type: 'collectionChanged', collection })
  core.world.emit({ type: 'variablesChanged', collection: id })
  return collection
}

export const collectionCommands = (core: Core) =>
  ({
    async collectionOpen() {
      const known = new Set(core.world.collections.map((collection) => collection.id))
      const next = collections().find((collection) => !known.has(collection.id))
      if (!next) return null
      core.world.collections.push(next)
      const collection = core.world.describe(next)
      core.world.emit({ type: 'collectionChanged', collection })
      return collection
    },
    async collectionCreate({ name }) {
      const id = core.nextId('nouvelle')
      const file: ParentFile = { info: { name }, request: {} }
      core.world.collections.push({ id, root: `/home/moi/${name}`, item: item('', file, []), environments: [], environment: null, protected: new Set(), proxies: new Set(), state: { type: 'ready' } })
      const collection = core.world.describe(core.world.collections.at(-1)!)
      core.world.emit({ type: 'collectionChanged', collection })
      return collection
    },
    async collectionRetry({ collection }) {
      settle(core, collection, { type: 'ready' })
    },
    async collectionClose({ collection }) {
      const at = core.world.collections.findIndex((other) => other.id === collection)
      if ([...core.world.open.values()].some((open) => open.collection?.id === collection && open.draft)) throw failure('ui.collection_has_drafts')
      core.world.collections.splice(at, 1)
    },
    async collectionIdentify({ collection, answer }) {
      const { secrets } = core.world
      if (answer.type === 'copy') for (const key of [...secrets.keys()]) if (key.startsWith(`${collection}\n`)) secrets.delete(key)
      return settle(core, collection, { type: 'ready' })
    },
    async collectionReclaim({ collection, take }) {
      const { state } = core.world.collection(collection)
      if (take && state.type === 'renewed') {
        core.world.needVault(null)
        for (const { name, scope } of state.secrets) core.world.secrets.set(secretKey(collection, fileOf(scope), name), `repris-${name}`)
      }
      return settle(core, collection, { type: 'ready' })
    },
    collectionTree: async ({ collection }) => core.world.tree(core.world.collection(collection)),
    async environmentSelect({ collection, environment }) {
      core.world.collection(collection).environment = environment
      core.world.emit({ type: 'variablesChanged', collection })
    },
    async environmentProtect({ collection, environment, protected: isProtected }) {
      const target = core.world.collection(collection)
      if (isProtected) target.protected.add(environment)
      else target.protected.delete(environment)
      core.world.emit({ type: 'collectionChanged', collection: core.world.describe(target) })
    },
  }) satisfies Partial<Commands>

/** Rien n'est jamais remplacé : un nom déjà pris en donne un autre. */
export function freeSegment(siblings: Array<Item>, name: string, extension: string, own?: Item): string {
  for (let i = 1; ; i++) {
    const segment = `${i === 1 ? name : `${name} (${i})`}${extension}`
    if (!siblings.some((other) => other !== own && other.segment === segment)) return segment
  }
}

/** Un environnement change dans le menu, pas dans l'arbre. */
function told(core: Core, target: FakeCollection, isEnvironment: boolean) {
  if (isEnvironment) core.world.emit({ type: 'collectionChanged', collection: core.world.describe(target) })
  else core.treeChanged(target.id)
}

/** Fichier et nom d'un environnement : le menu et `extends` ne le connaissent que par son nom, qui change donc avec le fichier. */
export function freeEnvironment(siblings: Array<Item>, name: string, own?: Item): { segment: string; name: string } {
  const segment = freeSegment(siblings, `environments/${name}`, '.yml', own)
  return { segment, name: segment.slice('environments/'.length, -'.yml'.length) }
}

function renameEnvironment(target: FakeCollection, renamed: Item, wanted: string): RelPath {
  const [from, before] = [renamed.segment, nameOf(renamed)]
  const { segment, name } = freeEnvironment(target.environments, wanted, renamed)
  renamed.value = { ...renamed.value, name }
  renamed.segment = segment
  if (target.protected.delete(from)) target.protected.add(renamed.segment)
  if (target.environment === from) target.environment = renamed.segment
  // Ceux qui l'étendent le citent par son nom.
  for (const other of target.environments) {
    const parents = parentsOf(other.value as EnvironmentFile)
    if (parents.includes(before)) other.value = { ...other.value, extends: parents.map((parent) => (parent === before ? name : parent)) }
  }
  return renamed.segment
}

export const itemCommands = (core: Core) =>
  ({
    async itemCreate({ collection, parent, after, kind, name }) {
      const target = core.world.collection(collection)
      if (kind === 'environment') {
        const free = freeEnvironment(target.environments, name)
        const created = item(free.segment, { name: free.name, variables: [] })
        target.environments.push(created)
        told(core, target, true)
        return created.segment
      }
      const file = kind === 'folder' ? { info: { name, type: 'folder' }, request: { auth: 'inherit' } } : { info: { name, type: 'http' }, http: { method: 'GET', url: '', auth: 'inherit' } }
      const siblings = core.world.find(target, parent).children ?? []
      const created = item(freeSegment(siblings, name, kind === 'folder' ? '' : '.yml'), file, kind === 'folder' ? [] : null)
      siblings.splice(after === null ? siblings.length : siblings.indexOf(core.world.find(target, after)) + 1, 0, created)
      foldersFirst(siblings)
      core.treeChanged(collection)
      return parent ? `${parent}/${created.segment}` : created.segment
    },
    async itemRename({ collection, path, name }) {
      const target = core.world.collection(collection)
      const renamed = core.world.find(target, path)
      const isEnvironment = target.environments.includes(renamed)
      let to = path
      if (isEnvironment) to = renameEnvironment(target, renamed, name)
      else {
        renamed.value = { ...renamed.value, info: { ...(renamed.value.info as object), name } }
        if (path) renamed.segment = freeSegment(core.world.siblings(target, path), name, renamed.children ? '' : '.yml', renamed)
        to = path && [...path.split('/').slice(0, -1), renamed.segment].join('/')
      }
      told(core, target, isEnvironment)
      if (!path) core.world.emit({ type: 'collectionChanged', collection: core.world.describe(target) })
      core.world.relocate(target, path, to)
      return to
    },
    async itemDuplicate({ collection, path }) {
      const target = core.world.collection(collection)
      const original = core.world.find(target, path)
      const copy = structuredClone(original)
      const name = `${nameOf(original)} (2)`
      const isEnvironment = target.environments.includes(original)
      const siblings = isEnvironment ? target.environments : core.world.siblings(target, path)
      const free = isEnvironment ? freeEnvironment(siblings, name) : { segment: freeSegment(siblings, name, copy.children ? '' : '.yml'), name }
      copy.segment = free.segment
      copy.value = isEnvironment ? { ...copy.value, name: free.name } : { ...copy.value, info: { ...(copy.value.info as object), name } }
      siblings.splice(siblings.indexOf(original) + 1, 0, copy)
      told(core, target, isEnvironment)
      return isEnvironment ? copy.segment : [...path.split('/').slice(0, -1), copy.segment].join('/')
    },
    async itemMove({ collection, path, parent, after }) {
      const target = core.world.collection(collection)
      const moved = core.world.find(target, path)
      const to = core.world.find(target, parent).children ?? []
      const before = after === null ? null : core.world.find(target, after)
      const from = core.world.siblings(target, path)
      from.splice(from.indexOf(moved), 1)
      moved.segment = freeSegment(to, moved.segment.replace(/\.yml$/, ''), moved.children ? '' : '.yml')
      to.splice(before ? to.indexOf(before) + 1 : 0, 0, moved)
      foldersFirst(to)
      core.treeChanged(collection)
      const arrived = parent ? `${parent}/${moved.segment}` : moved.segment
      core.world.relocate(target, path, arrived)
      return arrived
    },
    async itemTrash({ collection, path, forgetSecrets }) {
      const target = core.world.collection(collection)
      const trashed = core.world.find(target, path)
      const isEnvironment = target.environments.includes(trashed)
      const siblings = isEnvironment ? target.environments : core.world.siblings(target, path)
      siblings.splice(siblings.indexOf(trashed), 1)
      if (target.environment === path) target.environment = null
      for (const key of forgetSecrets ? [...core.world.secrets.keys()] : []) if (key.startsWith(`${collection}\n${path}`)) core.world.secrets.delete(key)
      told(core, target, isEnvironment)
    },
  }) satisfies Partial<Commands>

/** Les dossiers d'abord, comme Bruno. */
export const foldersFirst = (items: Array<Item>) => items.sort((a, b) => Number(b.children !== null) - Number(a.children !== null))

/** Situation « conflit » : un collègue modifie la requête pendant que l'utilisateur l'édite. */
function colleague(core: Core): () => void {
  let isDone = core.scenario !== 'conflict'
  return () => {
    if (isDone) return
    isDone = true
    const target = core.world.find(core.world.collections[0]!, 'Clients/Créer un client.yml')
    const change = (value: Record<string, unknown>) => {
      const file = value as RequestFile
      return { ...file, http: { ...file.http, url: '{{host}}/v2/clients', headers: file.http?.headers?.slice(0, 3) } }
    }
    setTimeout(() => core.world.changeOutside(target, change), 30)
    // `again` : il recommence, tant de ms plus tard.
    const again = Number(core.options.get('again'))
    if (again) setTimeout(() => core.world.changeOutside(target, (value) => ({ ...value, http: { ...(value as RequestFile).http, url: '{{host}}/v3/encore' } })), again)
  }
}

export const documentCommands = (core: Core) => {
  const changeOutside = colleague(core)
  return {
    async docOpen({ collection, path }) {
      if (!core.world.collections.some(({ id }) => id === collection)) throw failure('store.missing', { path })
      const target = core.world.collection(collection)
      core.world.reach(target)
      const found = core.world.find(target, path)
      return core.world.toDoc(core.world.openItem(target, found, nameOf(found)))
    },
    async docNew({ collection }) {
      const target = collection === null ? null : core.world.collection(collection)
      return core.world.toDoc(core.world.openItem(target, null, core.options.get('language') === 'en' ? 'Untitled' : 'Sans titre', BLANK))
    },
    async docRead({ doc }) {
      const open = core.world.document(doc)
      if (open.collection && !open.draft) core.world.reach(open.collection)
      return core.world.toDoc(open)
    },
    async docDraft({ doc, revision, base, content }) {
      const draft = core.world.draft(core.world.document(doc), revision, base, content)
      changeOutside()
      return draft
    },
    async docSave({ doc, revision }) {
      const open = core.world.document(doc)
      core.world.check(open, revision)
      return core.world.save(open)
    },
    async docSaveAs({ doc, revision, collection, parent, name }) {
      const open = core.world.document(doc)
      core.world.check(open, revision)
      const target = core.world.collection(collection)
      const value = open.draft?.type === 'value' ? open.draft.value : (open.item?.value ?? {})
      const siblings = core.world.find(target, parent).children ?? []
      open.item = item(freeSegment(siblings, name, '.yml'), { info: { name, type: 'http' }, ...value }, null)
      open.item.value.info = { ...(open.item.value.info as object), name }
      core.world.moveSecrets(open)
      const from = core.world.ownKey(open)
      Object.assign(open, { collection: target, draft: null, base: 1 })
      siblings.push(open.item)
      core.world.takeSecrets(from, open)
      core.treeChanged(collection)
      return core.world.toDoc(open)
    },
    async docClose({ doc }) {
      const open = core.world.open.get(doc)
      if (open) core.world.forgetApart(open)
      core.world.open.delete(doc)
    },

  } satisfies Partial<Commands>
}

/** Conflit avec le disque, passage du texte au formulaire. */
export const versionCommands = (core: Core) =>
  ({
    docCompare: async ({ doc }) => core.world.compare(core.world.document(doc)),
    async docKeep({ doc }) {
      const open = core.world.document(doc)
      open.base = open.item?.version ?? 0
      return core.world.toDoc(open)
    },
    async docRevert({ doc }) {
      const open = core.world.document(doc)
      // Rien à relire : ce qui est à l'écran est tout ce qui reste, et l'écran l'apprend.
      if (open.item && core.world.pathOf(open) === null) {
        core.world.emit({ type: 'docChanged', doc: core.world.toDoc(open) })
        throw failure('store.missing', { path: open.item.segment })
      }
      core.world.forgetApart(open)
      Object.assign(open, { draft: null, base: open.item?.version ?? 0 })
      return core.world.toDoc(open)
    },
    docAsText: async ({ doc }) => core.world.convert(core.world.document(doc), true),
    docAsForm: async ({ doc }) => core.world.convert(core.world.document(doc), false),
  }) satisfies Partial<Commands>
