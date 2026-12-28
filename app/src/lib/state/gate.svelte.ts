// Un geste a besoin d'un secret, et le coffre est fermé, ou cette collection attend de savoir à qui elle est : le demander,
// puis refaire le geste. Jamais au démarrage, ni pour une lecture de fond (docs/06, section 4).

import type { Api, CollectionId, Commands, DocId, Failure, ImportId, Vault } from '../api'
import { failureOf } from '../api/failure'

/** Commandes qu'un geste envoie et que le coffre peut refuser. */
const GESTURES = new Set<string>([
  'settingsSave', 'docSaveAs', 'variableSave', 'secretReveal', 'secretCopy', 'secretForget', 'tokenFetch', 'requestSend', 'importApply', 'collectionReclaim',
] satisfies Array<keyof Commands>)
const VAULT_CODES = ['secrets.passphrase_required', 'secrets.no_key', 'secrets.keyring', 'secrets.key_missing', 'secrets.damaged']

/** Le refus et l'état du coffre arrivent par deux voies : le second peut suivre de peu. */
const NEWS = { step: 50, limit: 250 }
const isClosed = (vault: Vault) => vault.type === 'locked' || vault.type === 'unavailable'

/** `isGesture` : un geste attend la réponse, et se refera. */
export type Asked = { about: 'vault'; isGesture: boolean } | { about: 'collection'; id: CollectionId; isGesture: boolean }
type About = Asked['about']
/** Ce qu'une commande cite : un document, une collection, un plan d'import. */
export type Cited = { doc?: DocId; collection?: CollectionId | null; plan?: ImportId }
type Window = { scriptsOf: (doc: DocId) => string | null; vault: Vault; collectionOf: (cited: Cited) => CollectionId | null; isClosing: boolean }

export class Gate {
  /** Une question de chaque sorte au plus. Le coffre se demande par-dessus l'autre : y répondre peut en avoir besoin. */
  asked = $state.raw<{ vault: Extract<Asked, { about: 'vault' }> | null; collection: Extract<Asked, { about: 'collection' }> | null }>({ vault: null, collection: null })
  #window: () => Window
  #open = new Map<About, { waiting: Promise<boolean>; settle: (isSettled: boolean) => void }>()

  constructor(window: () => Window) {
    this.#window = window
  }

  /** Même cœur, dont les commandes refusées par le coffre posent la question puis repartent. */
  guard(api: Api): Api {
    return new Proxy(api, {
      get: (target, name: string) => {
        const command = (target as unknown as Record<string, (args: unknown) => Promise<unknown>>)[name]!
        if (!GESTURES.has(name)) return command
        return async (args: Cited & { scripts?: string | null }) => {
          for (;;) {
            if (name === 'requestSend' && args.scripts && this.#window().scriptsOf(args.doc!) !== args.scripts) {
              throw { code: 'ui.doc_stale', params: {}, field: null }
            }
            try {
              return await command(args)
            } catch (reason) {
              if (!(await this.#mayRetry(failureOf(reason), args))) throw reason
            }
          }
        }
      },
    })
  }

  async #mayRetry({ code }: Failure, cited: Cited): Promise<boolean> {
    if (this.#window().isClosing) return false
    const id = code === 'secrets.copy' ? this.#window().collectionOf(cited) : null
    if (id) return this.ask({ about: 'collection', id, isGesture: true })
    if (!VAULT_CODES.includes(code)) return false
    for (let waited = 0; !isClosed(this.#window().vault) && waited < NEWS.limit; waited += NEWS.step) await new Promise((done) => setTimeout(done, NEWS.step))
    return isClosed(this.#window().vault) && this.ask({ about: 'vault', isGesture: true })
  }

  /** Rend vrai si le geste peut se refaire. Deux champs quittés ensemble attendent la même réponse. */
  async ask(asked: Asked): Promise<boolean> {
    // Jamais l'inverse : le coffre reste au-dessus.
    if (asked.about === 'collection') await this.#open.get('vault')?.waiting
    const open = this.#open.get(asked.about)
    if (open) return open.waiting
    let settle: (isSettled: boolean) => void = () => {}
    const waiting = new Promise<boolean>((answer) => (settle = answer))
    this.#open.set(asked.about, { waiting, settle })
    this.asked = { ...this.asked, [asked.about]: asked }
    return waiting
  }

  answer(about: About, isSettled: boolean) {
    const open = this.#open.get(about)
    this.#open.delete(about)
    this.asked = { ...this.asked, [about]: null }
    open?.settle(isSettled)
  }
}
