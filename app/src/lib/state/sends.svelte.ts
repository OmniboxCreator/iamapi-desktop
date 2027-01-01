// Envois : un par document au plus, plusieurs documents à la fois. Chaque document garde sa dernière réponse.

import { SvelteMap } from 'svelte/reactivity'
import type { CollectionId, DocId, Environment, Exchange, Failure, Phase, RelPath, ResponseId, SendId } from '../api'
import { failureOf } from '../api/failure'
import { relocated } from '../tree'

/** Rust garde autant de réponses (docs/06, section 6). */
export const RECENT_LIMIT = 20

export type Step = { phase: Phase; at: number }
export type Current = {
  id: SendId
  startedAt: number
  steps: Array<Step>
  /** Environnement et adresse réelle de cet envoi, même si l'écran a changé depuis. Vide : pas encore connue. */
  environment: Environment | null
  address: string
  /** Rust l'a reçu : l'annuler passe par lui. */
  isHanded: boolean
  isCancelled: boolean
}
/** `address` : adresse réelle, masquée. Vide : pas encore connue. */
export type Broken = { failure: Failure; steps: Array<Step>; address: string; at: number }
/** Collection et chemin permettent de rouvrir une requête dont l'onglet a été fermé. */
export type Recent = { doc: DocId; name: string; collection: CollectionId | null; path: RelPath | null; exchange: Exchange }
type Source = Omit<Recent, 'doc' | 'exchange'> & { id: DocId }
/** `hand` : à appeler juste avant de confier l'envoi à Rust. Rejette s'il a été annulé entre-temps. */
type Call = (send: SendId, hand: (address: string) => void) => Promise<Exchange>

const CANCELLED: Failure = { code: 'ui.cancelled', params: {}, field: null }

export class DocumentSends {
  current = $state.raw<Current | null>(null)
  last = $state.raw<Exchange | null>(null)
  /** Dernier envoi sans réponse. */
  broken = $state.raw<Broken | null>(null)
  /** Dernier envoi annulé, alors qu'une réponse plus ancienne reste affichée. */
  isCancelled = $state(false)
  /** L'envoi annulé avait été confié à Rust : le serveur a pu le recevoir. */
  mayHaveLeft = $state(false)
  /** Envoi passé rouvert depuis « Derniers envois ». */
  viewed = $state.raw<Exchange | null>(null)

  get shown(): Exchange | null {
    return this.viewed ?? (this.broken ? null : this.last)
  }
}

export class Sends {
  #byDocument = new SvelteMap<DocId, DocumentSends>()
  recent = $state.raw<Array<Recent>>([])

  of(doc: DocId): DocumentSends {
    return this.#byDocument.get(doc) ?? EMPTY
  }

  #writable(doc: DocId): DocumentSends {
    let sends = this.#byDocument.get(doc)
    if (!sends) this.#byDocument.set(doc, (sends = new DocumentSends()))
    return sends
  }

  /** Ne rejette jamais : l'échec s'affiche à la place de la réponse. */
  async run(doc: Source, environment: Environment | null, call: Call): Promise<'done' | 'failed' | 'cancelled' | 'busy'> {
    const sends = this.#writable(doc.id)
    if (sends.current) return 'busy'
    const id = crypto.randomUUID()
    sends.current = { id, startedAt: Date.now(), steps: [], environment, address: '', isHanded: false, isCancelled: false }
    try {
      const exchange = await call(id, (address) => {
        if (sends.current!.isCancelled) throw CANCELLED
        sends.current = { ...sends.current!, address, isHanded: true }
      })
      Object.assign(sends, { last: exchange, broken: null, viewed: null, isCancelled: false })
      const { name, collection, path } = doc
      this.recent = [{ doc: doc.id, name, collection, path, exchange }, ...this.recent].slice(0, RECENT_LIMIT)
      return 'done'
    } catch (reason) {
      const failure = failureOf(reason)
      const isCancelled = failure.code === 'ui.cancelled'
      const keepsResponse = isCancelled && sends.last !== null
      const { steps = [], isHanded = false, address = '' } = sends.current ?? {}
      Object.assign(sends, { viewed: null, isCancelled, mayHaveLeft: isHanded, broken: keepsResponse ? null : { failure, steps, address, at: Date.now() } })
      return isCancelled ? 'cancelled' : 'failed'
    } finally {
      sends.current = null
    }
  }

  /** Marque l'envoi annulé. Rend son identifiant si Rust doit l'arrêter. */
  cancel(doc: DocId): SendId | null {
    const sends = this.of(doc)
    if (!sends.current) return null
    const { id, isHanded } = sends.current
    sends.current = { ...sends.current, isCancelled: true }
    return isHanded ? id : null
  }

  progress(send: SendId, phase: Phase, at: number) {
    for (const sends of this.#byDocument.values()) {
      if (sends.current?.id !== send) continue
      sends.current = { ...sends.current, steps: [...sends.current.steps, { phase, at }] }
    }
  }

  view(doc: DocId, exchange: Exchange) {
    const sends = this.#writable(doc)
    sends.viewed = exchange.response === sends.last?.response && !sends.broken ? null : exchange
  }

  back(doc: DocId) {
    this.#writable(doc).viewed = null
  }

  /** Efface ce que le volet montre, et l'ôte des envois passés. Rend la réponse à effacer par Rust. */
  clear(doc: DocId): ResponseId | null {
    const sends = this.#writable(doc)
    const dropped = (sends.viewed ?? sends.last)?.response ?? null
    if ((sends.last?.response ?? null) === dropped) Object.assign(sends, { last: null, broken: null, isCancelled: false })
    sends.viewed = null
    this.recent = this.recent.filter(({ exchange }) => exchange.response !== dropped)
    return dropped
  }

  forgetFailure(doc: DocId) {
    if (this.#byDocument.has(doc)) this.#writable(doc).broken = null
  }

  forget(doc: DocId) {
    this.#byDocument.delete(doc)
    // Sans fichier, plus rien ne permet de la rouvrir.
    this.recent = this.recent.filter((recent) => recent.doc !== doc || recent.path !== null)
  }

  /** Où est maintenant ce document : rangé dans son premier fichier, ou privé du sien, ses envois passés se rouvrent de là. */
  file({ id, name, collection, path }: Source) {
    if (this.recent.some((recent) => recent.doc === id)) this.recent = this.recent.map((recent) => (recent.doc === id ? { ...recent, name, collection, path } : recent))
  }

  /** Requête ou dossier renommé ou déplacé : les envois passés se rouvrent à sa nouvelle place. */
  relocate(collection: CollectionId, from: RelPath, to: RelPath) {
    this.recent = this.recent.map((recent) => (recent.collection === collection && recent.path !== null ? { ...recent, path: relocated(recent.path, from, to) } : recent))
  }

  /** Vide la liste. Rend les réponses qu'aucun document n'affiche plus, à effacer par Rust. */
  clearRecent(): Array<ResponseId> {
    const kept = new Set([...this.#byDocument.values()].map((sends) => sends.last?.response))
    for (const sends of this.#byDocument.values()) sends.viewed = null
    const dropped = this.recent.map(({ exchange }) => exchange.response).filter((response) => !kept.has(response))
    this.recent = []
    return dropped
  }
}

const EMPTY = new DocumentSends()
