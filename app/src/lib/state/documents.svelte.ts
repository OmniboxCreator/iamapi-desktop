// Documents ouverts et brouillons. Rust fait foi à la dernière révision reçue ; ici ne vivent que les frappes qu'il
// n'a pas encore (docs/06, section 6).

import { SvelteMap } from 'svelte/reactivity'
import type { Api, CollectionId, Content, Doc, DocId, DocKind, DocState, Failure, RelPath } from '../api'
import { failureOf } from '../api/failure'
import { misshapen } from '../shape'

const PAUSE_MS = 300
const MAX_WAIT_MS = 1000
// shortcut: le document entier repart à chaque brouillon. Un corps de plusieurs Mo coûte plus d'une image : l'attente
// grandit alors avec le coût mesuré ; n'envoyer que les différences si des équipes éditent de tels corps.
const COST_FACTOR = 20

export class OpenDocument {
  readonly id: DocId
  readonly kind: DocKind
  collection = $state<CollectionId | null>(null)
  path = $state<RelPath | null>(null)
  name = $state('')
  content = $state.raw<Content>({ type: 'text', text: '' })
  revision = $state(0)
  state = $state<DocState>('saved')
  issues = $state.raw<Array<Failure>>([])
  base = $state<string | null>(null)
  /** Avance à chaque version rendue ou annoncée par Rust : ce qui a été lu avant est dépassé. */
  received = $state(0)
  /** Dernière révision que Rust connaît : c'est elle que citent les commandes. */
  confided = $state(0)
  /** Révision d'ici dont Rust a le contenu. Plus haute que `confided` après `revert`. */
  sent = 0

  constructor(doc: Doc) {
    this.id = doc.id
    this.kind = doc.kind
    this.replace(doc)
  }

  replace(doc: Doc) {
    Object.assign(this, {
      collection: doc.collection,
      path: doc.path,
      name: doc.name,
      content: doc.content,
      revision: doc.revision,
      state: doc.state,
      issues: doc.issues,
      base: doc.base,
      confided: doc.revision,
      sent: doc.revision,
    })
  }

  get isModified() {
    return this.state !== 'saved'
  }
  /** Champ que le formulaire ne sait pas montrer : le fichier s'ouvre alors en texte. */
  get misshapen(): string | null {
    return this.content.type === 'value' ? misshapen(this.content.value, this.kind) : null
  }
  /** Objet du fichier ; vide si le document est ouvert en texte ou illisible. */
  get value(): Record<string, unknown> {
    return this.content.type === 'value' ? this.content.value : {}
  }
}

type Pending = { timer: ReturnType<typeof setTimeout> | null; since: number; sending: Promise<void> | null; cost: number }

export class Documents {
  #api: Api
  #open = new SvelteMap<DocId, OpenDocument>()
  #pending = new Map<DocId, Pending>()
  /** En train de se fermer : leurs frappes sont abandonnées, et Rust ne les connaît peut-être déjà plus. */
  #closing = new Set<DocId>()
  #onChange: (doc: OpenDocument, isReceived: boolean) => void
  #onFailure: (failure: Failure) => void

  /** `onChange` : contenu ou état changé ; `isReceived` : version rendue ou annoncée par Rust. `onFailure` : brouillon non confié. */
  constructor(api: Api, onChange: (doc: OpenDocument, isReceived: boolean) => void, onFailure: (failure: Failure) => void) {
    this.#api = api
    this.#onChange = onChange
    this.#onFailure = onFailure
  }

  get(id: DocId | null): OpenDocument | null {
    return (id !== null && this.#open.get(id)) || null
  }
  get all(): Array<OpenDocument> {
    return [...this.#open.values()]
  }
  find(collection: CollectionId, path: RelPath) {
    return this.all.find((doc) => doc.collection === collection && doc.path === path) ?? null
  }

  /** Document rendu ou annoncé par Rust. */
  receive(received: Doc): OpenDocument {
    const doc = this.#open.get(received.id)
    if (!doc) {
      const added = new OpenDocument(received)
      this.#open.set(received.id, added)
      this.#onChange(added, true)
      return added
    }
    if (received.revision >= doc.revision) doc.replace(received)
    // L'utilisateur a tapé depuis : son texte reste, avec la version du fichier dont il part (`base`), et l'enregistrement
    // qui se termine n'est pas le sien.
    else Object.assign(doc, { collection: received.collection, path: received.path, name: received.name, state: received.state === 'saved' ? 'draft' : received.state })
    doc.received++
    this.#onChange(doc, true)
    return doc
  }

  edit(doc: OpenDocument, content: Content) {
    doc.content = content
    doc.revision++
    if (doc.state === 'saved') doc.state = 'draft'
    this.#schedule(doc)
    this.#onChange(doc, false)
  }

  /** `change` rend une copie : l'objet reçu porte des champs inconnus à garder. */
  editValue<File extends object>(doc: OpenDocument, change: (file: File) => File) {
    if (doc.content.type !== 'value') return
    this.edit(doc, { type: 'value', value: change(doc.content.value as File) as Record<string, unknown> })
  }

  #slot(id: DocId): Pending {
    let pending = this.#pending.get(id)
    if (!pending) this.#pending.set(id, (pending = { timer: null, since: 0, sending: null, cost: 0 }))
    return pending
  }

  #schedule(doc: OpenDocument) {
    const pending = this.#slot(doc.id)
    if (pending.timer) clearTimeout(pending.timer)
    else pending.since = Date.now()
    const slow = pending.cost * COST_FACTOR
    const left = Math.max(MAX_WAIT_MS, slow) - (Date.now() - pending.since)
    const confide = () => void this.flush(doc.id).catch(() => {})
    pending.timer = setTimeout(confide, Math.max(0, Math.min(Math.max(PAUSE_MS, slow), left)))
  }

  /** Confie tout de suite les dernières frappes et attend la réponse. À appeler avant toute action de Rust. */
  async flush(id: DocId): Promise<void> {
    const pending = this.#slot(id)
    if (pending.timer) clearTimeout(pending.timer)
    pending.timer = null
    // Une seule commande à la fois : les révisions arrivent dans l'ordre.
    while (pending.sending) await pending.sending
    const doc = this.#open.get(id)
    if (!doc || doc.sent >= doc.revision || this.#closing.has(id)) return
    pending.sending = this.#confide(doc, pending).finally(() => (pending.sending = null))
    return pending.sending
  }

  async #confide(doc: OpenDocument, pending: Pending) {
    const { revision, base, content } = doc
    const started = performance.now()
    const call = this.#api.docDraft({ doc: doc.id, revision, base, content })
    pending.cost = performance.now() - started
    try {
      const { state, issues } = await call
      doc.confided = doc.sent = revision
      if (doc.revision !== revision) return
      const isNews = doc.state !== state || doc.issues.length > 0 || issues.length > 0
      doc.state = state
      doc.issues = issues
      if (isNews) this.#onChange(doc, false)
    } catch (reason) {
      this.#onFailure(failureOf(reason))
      throw reason
    }
  }

  /** Un dossier ou l'environnement peuvent avoir des frappes que l'envoi doit prendre en compte. */
  async flushAll() {
    await Promise.all(this.all.map((doc) => this.flush(doc.id)))
  }

  /** Oublie les frappes en attente : un brouillon abandonné ne doit pas renaître. */
  async #discard(id: DocId) {
    const pending = this.#slot(id)
    if (pending.timer) clearTimeout(pending.timer)
    pending.timer = null
    await pending.sending?.catch(() => {})
  }

  async revert(doc: OpenDocument) {
    await this.#discard(doc.id)
    const local = doc.revision
    const received = await this.#api.docRevert({ doc: doc.id })
    // Geste explicite : ce que Rust rend remplace l'écran, même s'il n'avait pas reçu les dernières frappes. Les
    // commandes citent la révision qu'il connaît, le compteur d'ici reste plus haut pour la frappe suivante.
    this.receive({ ...received, revision: Math.max(received.revision, local) })
    doc.confided = received.revision
  }

  /** Conflit : le brouillon repart de la version du disque, sans rien écrire. */
  async keep(doc: OpenDocument) {
    await this.flush(doc.id)
    this.receive(await this.#api.docKeep({ doc: doc.id }))
  }

  async close(id: DocId) {
    this.#closing.add(id)
    try {
      await this.#discard(id)
      await this.#api.docClose({ doc: id })
      this.#open.delete(id)
      this.#pending.delete(id)
    } finally {
      this.#closing.delete(id)
    }
  }
}
