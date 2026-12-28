// Ce que Rust sait d'un document : variables visibles et requête telle qu'elle partirait.

import { SvelteMap } from 'svelte/reactivity'
import type { Api, DocId, Failure, Preview, RelPath, Token, Variable } from '../api'
import { failureOf } from '../api/failure'
import { placeOf, readAt } from '../places'
import type { Documents, OpenDocument } from './documents.svelte'

const PREVIEW_DELAY_MS = 150

export type Context = {
  /** `null` : pas encore lues. */
  variables: ReadonlyMap<string, Variable> | null
  /** Pourquoi elles n'ont pas pu être lues : parent absent ou boucle d'un environnement, par exemple. */
  unread: Failure | null
  preview: Preview | null
  /** Ce qui empêcherait l'envoi. */
  failure: Failure | null
  /** Jeton de l'authentification OAuth 2.0 qui s'applique. `null` : pas d'OAuth 2.0, ou état inconnu. */
  token: Token | null
}

const NOTHING: Context = { variables: null, unread: null, preview: null, failure: null, token: null }

/** Type de l'authentification qui s'applique : la sienne, sinon celle dont hérite l'aperçu. */
export function authKind(doc: OpenDocument, preview: Preview | null): string {
  const own = readAt(doc.value, placeOf(doc.kind, 'auth')) as string | { type?: string } | null | undefined
  return own === 'inherit' ? (preview?.auth?.kind ?? '') : typeof own === 'object' ? (own?.type ?? '') : ''
}

export class Contexts {
  #api: Api
  #documents: Documents
  #environmentOf: (doc: OpenDocument) => RelPath | null
  #byDocument = new SvelteMap<DocId, Context>()
  #timers = new Map<DocId, ReturnType<typeof setTimeout>>()
  #running = new Map<DocId, Promise<void>>()
  /** Ce que montre l'aperçu : version du document et environnement. Absent : à recalculer. */
  #shown = new Map<DocId, string>()
  /** Documents dont les variables sont à relire avec le prochain aperçu. */
  #outdated = new Set<DocId>()

  constructor(api: Api, documents: Documents, environmentOf: (doc: OpenDocument) => RelPath | null) {
    this.#api = api
    this.#documents = documents
    this.#environmentOf = environmentOf
  }

  of(doc: DocId): Context {
    return this.#byDocument.get(doc) ?? NOTHING
  }

  /** L'environnement a changé : ni l'ancienne adresse réelle ni ses valeurs ne doivent plus se lire, même un instant. */
  invalidate() {
    this.#shown.clear()
    for (const doc of this.#byDocument.keys()) {
      this.#outdated.add(doc)
      this.#set(doc, NOTHING)
    }
  }

  forget(doc: DocId) {
    clearTimeout(this.#timers.get(doc))
    this.#timers.delete(doc)
    this.#running.delete(doc)
    this.#shown.delete(doc)
    this.#outdated.delete(doc)
    this.#byDocument.delete(doc)
  }

  /** Après une frappe ou une relecture. `withVariables` : celles de la requête ont pu changer. */
  schedule(doc: OpenDocument, withVariables = false) {
    // Dossier, collection, environnement : ce qu'on y tape change les variables qu'ils montrent.
    if (withVariables || doc.kind !== 'request') this.#outdate(doc)
    clearTimeout(this.#timers.get(doc.id))
    this.#timers.set(doc.id, setTimeout(() => void this.preview(doc), PREVIEW_DELAY_MS))
  }

  /** Après un changement d'environnement, de valeur ou d'onglet. */
  async refresh(doc: OpenDocument) {
    this.#outdate(doc)
    await this.preview(doc)
  }

  #outdate(doc: OpenDocument) {
    this.#outdated.add(doc.id)
    this.#shown.delete(doc.id)
  }

  /**
   * Un seul calcul à la fois par document. La promesse n'est tenue qu'une fois à l'écran l'aperçu de ce qui y était à
   * l'appel, ou de plus récent : une question ou un envoi peut s'y fier.
   */
  preview(doc: OpenDocument): Promise<void> {
    clearTimeout(this.#timers.get(doc.id))
    const next = (this.#running.get(doc.id) ?? Promise.resolve()).then(() => this.#compute(doc))
    this.#running.set(doc.id, next)
    return next
  }

  async #compute(doc: OpenDocument) {
    // `received` : un fichier relu garde sa révision, c'est la webview qui la compte.
    const subject = () => `${doc.revision} ${doc.received} ${doc.content.type} ${this.#environmentOf(doc)}`
    if (this.#shown.get(doc.id) === subject()) return
    // Une demande arrivée pendant ce calcul repose la marque : ses variables seront relues par le suivant.
    const isOutdated = this.#outdated.delete(doc.id)
    const refused = await this.#documents.flush(doc.id).then(() => null, failureOf)
    const asked = subject()
    // Une frappe glissée depuis : Rust ne l'a pas encore, l'aperçu qu'il rendra n'est pas celui de l'écran.
    const isBehind = !refused && doc.sent < doc.revision
    const [variables, preview] = await Promise.all([isOutdated ? this.#readVariables(doc) : null, refused ? { preview: null, failure: refused } : this.#readRequest(doc)])
    // Plus vieux que l'écran : la frappe ou le choix qui l'a dépassé a déjà demandé le suivant.
    if (isBehind || asked !== subject() || !this.#documents.get(doc.id)) return void (isOutdated && this.#outdated.add(doc.id))
    this.#shown.set(doc.id, asked)
    this.#set(doc.id, { ...preview, ...variables })
  }

  /** Illisibles pour l'instant : la table d'avant reste. */
  async #readVariables(doc: OpenDocument): Promise<Partial<Context>> {
    try {
      const variables = await this.#api.variablesList({ doc: doc.id })
      return { variables: new Map(variables.map((variable) => [variable.name, variable])), unread: null }
    } catch (reason) {
      return { unread: failureOf(reason) }
    }
  }

  /** L'aperçu, puis le jeton de l'authentification qu'il dit : elle a pu changer avec cette frappe. */
  async #readRequest(doc: OpenDocument): Promise<Partial<Context>> {
    const read = await this.#readPreview(doc)
    if (authKind(doc, read.preview ?? null) !== 'oauth2') return { ...read, token: null }
    return { ...read, token: await this.#api.tokenRead({ doc: doc.id }).catch(() => null) }
  }

  async #readPreview(doc: OpenDocument): Promise<Partial<Context>> {
    if (doc.kind !== 'request' || doc.content.type !== 'value') return { preview: null, failure: null }
    try {
      return { preview: await this.#api.requestPreview({ doc: doc.id, revision: doc.confided, environment: this.#environmentOf(doc), answers: [] }), failure: null }
    } catch (reason) {
      return { preview: null, failure: failureOf(reason) }
    }
  }

  #set(doc: DocId, change: Partial<Context>) {
    this.#byDocument.set(doc, { ...this.of(doc), ...change })
  }
}
