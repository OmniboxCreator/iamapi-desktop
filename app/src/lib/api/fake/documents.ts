// Fichiers, documents ouverts et brouillons du faux cœur.

import { placeOf, readAt } from '../../places'
import type { EnvironmentFile, FileVariable, ParentFile, RequestFile } from '../index'
import type { AllowedServer, AppEvent, Collection, CollectionId, Comparison, Content, Doc, DocId, DocKind, Draft, Failure, RelPath, ScriptAccess, Side, TreeNode, Vault } from '../types'
import { kindOf, secretKey, type FakeCollection, type Item } from './data'
import { issuesOf, mask, typedInClear, unmask } from './issues'
import { Disk } from './joined'
import { DraftLines, isApart } from './lines'
import { failure, fromYaml, toYaml } from './text'

/** `draft` porte les vraies valeurs, comme dans Rust : elles sont masquées en sortant. `lines` : ses variables. `source` : ce que désignent leurs repères. `unchecked` : serveurs dont le certificat n'est pas contrôlé. */
export type Open = { id: DocId; collection: FakeCollection | null; item: Item | null; kind: DocKind; draft: Content | null; lines: DraftLines | null; asText: boolean; name: string; revision: number; base: number; source: Record<string, unknown>; unchecked: Set<string> }

const parentOf = (path: RelPath) => path.split('/').slice(0, -1).join('/')
const same = (a: unknown, b: unknown) => JSON.stringify(a) === JSON.stringify(b)
/** Requête « Sans titre » que personne n'a encore touchée. */
export const BLANK: Content = { type: 'value', value: { http: { method: 'GET', url: '', auth: 'inherit' } } satisfies RequestFile }
export const nameOf = (item: Item) => String((item.value as EnvironmentFile).name ?? (item.value as ParentFile).info?.name ?? item.segment.replace(/\.yml$/, ''))

export class World {
  globals: Array<FileVariable> = []
  /** Accord donné aux scripts, serveurs acceptés et variables écrites par eux, par collection. */
  readonly scripts = new Map<CollectionId, ScriptAccess>()
  readonly servers = new Map<CollectionId, Array<AllowedServer>>()
  readonly session = new Map<CollectionId, Array<FileVariable>>()
  readonly collections: Array<FakeCollection>
  readonly secrets: Map<string, string>
  readonly open = new Map<DocId, Open>()
  readonly disk = new Disk()
  vault: Vault = { type: 'ready' }
  #tries = 0
  emit: (event: AppEvent) => void = () => {}

  constructor(collections: Array<FakeCollection>, secrets: Map<string, string>) {
    this.collections = collections
    this.secrets = secrets
  }

  // ---- Collections et arbre

  collection(id: CollectionId | null): FakeCollection {
    const found = this.collections.find((collection) => collection.id === id)
    if (!found) throw failure('store.unreachable', { path: String(id) })
    return found
  }

  describe({ id, root, item, environments, environment, state, ...rest }: FakeCollection): Collection {
    const isThere = state.type !== 'unreachable'
    return {
      id,
      scripts: this.scripts.get(id) ?? 'off',
      root,
      // Injoignable, seul le nom de son dossier est connu.
      name: isThere ? nameOf(item) : root.split('/').at(-1)!,
      allowedFiles: this.disk.allowed(id),
      allowedCertificates: [],
      state,
      environment: isThere ? environment : null,
      environments: (isThere ? environments : []).map((env) => ({
        path: env.segment,
        name: nameOf(env),
        color: (env.value as EnvironmentFile).color ?? null,
        address: this.#serverOf(env),
        protected: rest.protected.has(env.segment),
        failure: null,
      })),
    }
  }

  #serverOf(environment: Item): string | null {
    const { variables = [] } = environment.value as EnvironmentFile
    const found = ['host', 'baseUrl'].flatMap((name) => variables.filter((variable) => variable.name === name && !variable.secret && variable.value))[0]
    return found ? String(found.value) : null
  }

  tree(collection: FakeCollection): Array<TreeNode> {
    this.reach(collection)
    const nodes: Array<TreeNode> = []
    const visit = (items: Array<Item>, parent: RelPath, depth: number) => {
      for (const item of items) {
        const path = parent ? `${parent}/${item.segment}` : item.segment
        const broken = item.broken === null ? null : this.#fault(item.broken)
        nodes.push({ path, depth, name: nameOf(item), kind: item.children ? 'folder' : kindOf(item.value), method: item.children ? '' : String((item.value as RequestFile).http?.method ?? ''), address: item.children ? '' : String((item.value as RequestFile).http?.url ?? ''), failure: broken })
        if (item.children) visit(item.children, path, depth + 1)
      }
    }
    visit(collection.item.children ?? [], '', 1)
    return nodes
  }

  #fault(text: string) {
    try {
      fromYaml(text)
      return null
    } catch (error) {
      return error as ReturnType<typeof failure>
    }
  }

  reach({ state }: FakeCollection) {
    if (state.type === 'unreachable') throw state.failure
  }

  /** Éléments qui mènent au chemin, collection comprise. */
  trail(collection: FakeCollection, path: RelPath): Array<Item> {
    const environment = collection.environments.find((item) => item.segment === path)
    if (environment) return [collection.item, environment]
    const trail = [collection.item]
    for (const segment of path ? path.split('/') : []) {
      const next = trail.at(-1)!.children?.find((item) => item.segment === segment)
      if (!next) throw failure('store.missing', { path })
      trail.push(next)
    }
    return trail
  }
  find = (collection: FakeCollection, path: RelPath) => this.trail(collection, path).at(-1)!
  siblings = (collection: FakeCollection, path: RelPath) => this.find(collection, parentOf(path)).children ?? []

  pathOf(open: Open): RelPath | null {
    if (!open.collection || !open.item) return null
    if (open.item === open.collection.item) return ''
    if (open.collection.environments.includes(open.item)) return open.item.segment
    const search = (item: Item, path: RelPath): RelPath | null => {
      for (const child of item.children ?? []) {
        const here = path ? `${path}/${child.segment}` : child.segment
        if (child === open.item) return here
        const deeper = search(child, here)
        if (deeper !== null) return deeper
      }
      return null
    }
    return search(open.collection.item, '')
  }

  // ---- Documents

  document(id: DocId): Open {
    const found = this.open.get(id)
    if (!found) throw failure('ui.doc_gone')
    return found
  }

  openItem(collection: FakeCollection | null, item: Item | null, name: string, draft: Content | null = null): Open {
    const existing = item && [...this.open.values()].find((open) => open.item === item)
    if (existing) return existing
    const isEnvironment = item && collection?.environments.includes(item)
    const kind: DocKind = isEnvironment ? 'environment' : item && item === collection?.item ? 'collection' : item?.children ? 'folder' : 'request'
    const open: Open = { id: crypto.randomUUID(), collection, item, kind, draft, lines: null, asText: false, name, revision: 1, base: item?.version ?? 0, source: {}, unchecked: new Set() }
    this.open.set(open.id, open)
    return open
  }

  #onDisk({ item, asText }: Open): Content {
    if (!item) return { type: 'value', value: {} }
    if (item.broken !== null) return asText ? { type: 'text', text: item.broken } : { type: 'unreadable', failure: this.#fault(item.broken)! }
    return asText ? { type: 'text', text: toYaml(item.value) } : { type: 'value', value: item.value }
  }

  /** Des objets neufs à chaque fois, comme à travers Tauri : l'écran ne reconnaît pas une ligne à son objet. */
  toDoc(open: Open): Doc {
    const content = open.draft ?? this.#onDisk(open)
    if (content.type === 'value') open.source = content.value
    return structuredClone(this.#render(open, content))
  }

  #render(open: Open, content: Content): Doc {
    const path = this.pathOf(open)
    const hasConflict = open.draft && open.item && open.base !== open.item.version
    const isBlank = !open.item && same(open.draft, BLANK)
    return {
      id: open.id,
      collection: open.collection?.id ?? null,
      path,
      kind: open.kind,
      name: open.item ? nameOf(open.item) : open.name,
      content: content.type === 'value' ? { type: 'value', value: mask(open.kind, content.value) } : content,
      revision: open.revision,
      base: open.item && !open.item.isBare ? String(open.base) : null,
      state: open.item && path === null ? 'deleted' : hasConflict ? 'conflict' : open.draft && !isBlank ? 'draft' : 'saved',
      issues: this.#issues(open.kind, content),
    }
  }

  #issues(kind: DocKind, content: Content): Array<Failure> {
    if (content.type === 'value') return issuesOf(kind, content.value)
    const fault = content.type === 'text' ? this.#fault(content.text) : null
    return fault ? [fault] : []
  }

  draft(open: Open, revision: number, base: string | null, given: Content): Draft {
    if (revision > open.revision) {
      const content: Content = given.type === 'value' ? { type: 'value', value: unmask(open.kind, given.value, open.source) } : given
      const isUnchanged = open.item && same(content, this.#onDisk(open)) && (base ?? String(open.item.version)) === String(open.item.version)
      this.#followLines(open, content)
      if (isUnchanged) this.moveSecrets(open, open.lines?.undone)
      Object.assign(open, { revision, base: Number(base ?? open.item?.version ?? 0), draft: isUnchanged ? null : content })
      // Ses requêtes en héritent.
      if (open.collection && open.kind !== 'request') this.emit({ type: 'variablesChanged', collection: open.collection.id })
    }
    const { state, issues } = this.#render(open, open.draft ?? this.#onDisk(open))
    return { state, issues }
  }

  check(open: Open, revision: number) {
    if (open.revision !== revision) throw failure('ui.doc_stale')
  }

  save(open: Open): Doc {
    const before = this.toDoc(open)
    if (before.state === 'conflict' || !open.item || !open.draft) return before
    if (before.state === 'deleted') throw failure('ui.parent_missing')
    const field = open.draft.type === 'value' ? typedInClear(open.kind, open.draft.value, open.item.broken === null ? open.item.value : null) : null
    if (field) throw failure('ui.secret_in_clear', {}, field)
    this.moveSecrets(open)
    this.#write(open.item, open.draft)
    open.draft = null
    this.announce(open)
    return this.toDoc(open)
  }

  /** Ses variables secrètes, d'une version à la suivante. Un texte illisible n'en dit rien. */
  #followLines(open: Open, content: Content) {
    if (content.type === 'unreadable' || (content.type === 'text' && this.#fault(content.text))) return
    const variables = (value: unknown) => (readAt(value, placeOf(open.kind, 'variables')) ?? []) as Array<FileVariable>
    open.lines ??= new DraftLines(variables(open.draft?.type === 'value' ? open.draft.value : (open.item?.value ?? {})))
    open.lines.follow(variables(content.type === 'text' ? fromYaml(content.text) : content.value))
  }

  /** Secrets de ce document, par leur nom au coffre. */
  #ownSecrets(open: Open) {
    const own = secretKey(open.collection?.id ?? '', this.ownKey(open), '')
    return [...this.secrets].filter(([key]) => key.startsWith(own)).map(([key, value]) => ({ key, value, name: key.slice(own.length), own }))
  }

  /** Une variable secrète renommée emporte sa valeur. Toutes ensemble : deux noms échangés donnent chacun la valeur de sa ligne. */
  moveSecrets(open: Open, moves = open.lines?.moves ?? []) {
    const moving = this.#ownSecrets(open).flatMap((secret) => moves.filter(({ from }) => from === secret.name).map(({ to }) => ({ ...secret, to })))
    for (const { key } of moving) this.secrets.delete(key)
    for (const { own, to, value } of moving) this.secrets.set(own + to, value)
    this.forgetApart(open)
  }

  /** Le brouillon a fini : ce qu'il gardait à part s'oublie. */
  forgetApart(open: Open) {
    for (const { key, name } of this.#ownSecrets(open)) if (isApart(name)) this.secrets.delete(key)
    open.lines = null
  }

  /** Nos propres écritures n'avancent pas `version` : elles ne créent pas de conflit. */
  #write(item: Item, content: Content) {
    if (content.type === 'value') Object.assign(item, { value: named(content.value, nameOf(item)), broken: null, isBare: false })
    if (content.type !== 'text') return
    const fault = this.#fault(content.text)
    item.broken = fault ? content.text : null
    if (!fault) item.value = fromYaml(content.text)
  }

  announce({ collection, kind }: Open) {
    if (!collection) return
    if (kind === 'environment') this.emit({ type: 'collectionChanged', collection: this.describe(collection) })
    else this.emit({ type: 'treeChanged', collection: collection.id })
    this.emit({ type: 'variablesChanged', collection: collection.id })
  }

  /** Modification venue d'ailleurs : `git pull`, autre éditeur. */
  changeOutside(item: Item, change: (value: Record<string, unknown>) => Record<string, unknown>) {
    item.value = change(item.value)
    item.version++
    for (const open of this.open.values()) {
      if (open.item !== item) continue
      if (!open.draft) open.base = item.version
      this.emit({ type: 'docChanged', doc: this.toDoc(open) })
    }
  }

  compare(open: Open): Comparison {
    const side = (content: Content): Side =>
      content.type === 'unreadable' ? content : { type: 'text', text: content.type === 'text' ? content.text : toYaml(content.value) }
    const isGone = this.pathOf(open) === null
    return { mine: side(open.draft ?? this.#onDisk(open)), disk: isGone ? { type: 'gone' } : side(this.#onDisk({ ...open, asText: false })) }
  }

  /** Texte ou formulaire. Le brouillon suit. */
  convert(open: Open, asText: boolean): Doc {
    const { content } = this.toDoc(open)
    if (asText && content.type === 'value') open.draft &&= { type: 'text', text: toYaml(content.value) }
    if (!asText && content.type === 'text') open.draft &&= { type: 'value', value: fromYaml(content.text) }
    if (!asText && open.item?.broken != null && !open.draft) throw this.#fault(open.item.broken)!
    open.asText = asText
    open.revision++
    return this.toDoc(open)
  }

  // ---- Secrets

  /** Portée des secrets de ce document : son chemin, ou lui-même tant qu'il n'a pas de fichier. */
  ownKey = (open: Open) => this.pathOf(open) ?? open.id

  /** Coffre fermé, ou copie pas encore identifiée : absent, comme dans Rust. */
  secret(collection: FakeCollection | null, path: string, name: string): string | undefined {
    if (this.vault.type !== 'ready' || collection?.state.type === 'copied') return undefined
    const open = [...this.open.values()].find((other) => other.draft && other.lines && other.collection === collection && this.ownKey(other) === path)
    return this.secrets.get(secretKey(collection?.id ?? '', path, open?.lines?.sourceOf(name) ?? name))
  }

  /** Premier enregistrement : les secrets d'une requête sans fichier suivent. */
  takeSecrets(from: string, open: Open) {
    for (const [key, value] of [...this.secrets]) {
      const [, path, name = ''] = key.split('\n')
      if (path === from) this.secrets.set(secretKey(open.collection?.id ?? '', this.ownKey(open), name), value)
    }
  }

  openVault() {
    this.vault = { type: 'ready' }
    this.emit({ type: 'vaultChanged', vault: this.vault })
    for (const { id } of this.collections) this.emit({ type: 'variablesChanged', collection: id })
  }

  /** À appeler avant toute commande qui a besoin du coffre. */
  needVault(collection: FakeCollection | null) {
    if (this.vault.type === 'locked') throw failure('secrets.passphrase_required')
    if (this.vault.type === 'unavailable') {
      // Trousseau que l'utilisateur déverrouille entre deux essais.
      if (this.vault.failure.code !== 'secrets.keyring' || !this.#tries++) throw this.vault.failure
      this.openVault()
    }
    if (collection?.state.type === 'copied') throw failure('secrets.copy')
  }

  /** Élément renommé ou déplacé : ses secrets et ses documents ouverts suivent. */
  relocate(collection: FakeCollection, from: RelPath, to: RelPath) {
    for (const [key, value] of [...this.secrets]) {
      const [owner = '', path = '', name = ''] = key.split('\n')
      if (owner !== collection.id || (path !== from && !path.startsWith(`${from}/`))) continue
      this.secrets.delete(key)
      this.secrets.set(secretKey(owner, to + path.slice(from.length), name), value)
    }
    for (const open of this.open.values()) {
      const path = open.collection === collection ? this.pathOf(open) : null
      if (path === to || path?.startsWith(`${to}/`)) this.emit({ type: 'docChanged', doc: this.toDoc(open) })
    }
  }

  /** Ce qui est à l'écran est ce qui part : le brouillon, sinon le fichier. */
  current(item: Item | null, own?: Open): Record<string, unknown> {
    const open = own ?? [...this.open.values()].find((other) => other.item === item)
    if (open?.draft?.type === 'value') return open.draft.value
    return item?.value ?? {}
  }
}

/** Le nom ne se change pas par un brouillon : celui du fichier reste. */
function named(value: Record<string, unknown>, name: string): Record<string, unknown> {
  if ('name' in value) return { ...value, name }
  return value.info ? { ...value, info: { ...(value.info as object), name } } : value
}
