// Demandes de jeton OAuth 2.0 faites sans envoyer de requête : une par document au plus. Le jeton reste dans Rust ; son
// état se lit avec l'aperçu (`contexts`).

import { SvelteMap } from 'svelte/reactivity'
import type { DocId, Failure, Phase, SendId } from '../api'

export type Asking = {
  id: SendId
  startedAt: number
  /** Le navigateur du système attend l'accord de l'utilisateur. */
  isBrowsing: boolean
}
type TokenRequest = {
  asking: Asking | null
  failure: Failure | null
  /** Ce à quoi répondait `failure` : version du document et environnement. */
  subject: string
}
const NOTHING: TokenRequest = { asking: null, failure: null, subject: '' }

export class TokenRequests {
  #byDocument = new SvelteMap<DocId, TokenRequest>()

  of(doc: DocId): TokenRequest {
    return this.#byDocument.get(doc) ?? NOTHING
  }

  begin(doc: DocId): SendId {
    const id = crypto.randomUUID()
    this.#byDocument.set(doc, { ...NOTHING, asking: { id, startedAt: Date.now(), isBrowsing: false } })
    return id
  }

  progress(send: SendId, phase: Phase) {
    for (const [doc, request] of this.#byDocument) {
      if (request.asking?.id === send) this.#byDocument.set(doc, { ...request, asking: { ...request.asking, isBrowsing: phase === 'authorize' } })
    }
  }

  /** `failure` : `null` si le jeton est là, ou si l'utilisateur a renoncé. */
  end(doc: DocId, failure: Failure | null = null, subject = '') {
    this.#byDocument.set(doc, { asking: null, failure, subject })
  }

  /** Refus reçu d'un envoi : une demande qui attend encore le navigateur reste à l'écran, annulable. */
  refuse(doc: DocId, failure: Failure, subject: string) {
    this.#byDocument.set(doc, { ...this.of(doc), failure, subject })
  }

  forget(doc: DocId) {
    this.#byDocument.delete(doc)
  }
}
