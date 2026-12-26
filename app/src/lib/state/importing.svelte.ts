// Import d'un fichier Postman : le plan, son nom et sa destination, puis le résultat, et de quoi l'annuler.

import type { Collection, CollectionId, Failure, ImportPlan, ImportResult, RelPath } from '../api'
import { failureOf } from '../api/failure'
import { failureText, t } from '../i18n.svelte'
import { rowKey } from '../tree'
import { forgetCollection, reveal } from './items'
import type { Workspace } from './workspace.svelte'

/** `collection` : `null` pour en créer une. */
export type Destination = { collection: CollectionId | null; parent: RelPath }

export class Importing {
  plan = $state.raw() as ImportPlan
  to = $state.raw() as Destination
  /** Tel que tapé. */
  name = $state('')
  result = $state.raw<ImportResult | null>(null)
  failure = $state.raw<Failure | null>(null)
  isBusy = $state(false)
  /** Fichiers déjà écrits, si l'import dure. */
  progress = $state.raw<{ written: number; total: number } | null>(null)
  /** Annulé pendant qu'il s'écrit. */
  isStopping = $state(false)
  /** Une fois l'import annulé : ce qui a été gardé. */
  kept = $state.raw<Array<RelPath> | null>(null)
  #ws: Workspace
  #placing: Promise<void> = Promise.resolve()
  #applying: Promise<unknown> = Promise.resolve()
  /** Ce que vaut le plan, ou le dernier demandé. `null` : refusé, à redemander. */
  #asked: { to: Destination; name: string } | null

  constructor(ws: Workspace, plan: ImportPlan, to: Destination) {
    this.#ws = ws
    this.plan = plan
    this.to = to
    this.name = plan.name
    this.#asked = { to, name: plan.name }
  }

  /** Refait le plan : les noms déjà pris dépendent du nom et de la destination. */
  place(to: Destination = this.to): Promise<void> {
    this.to = to
    const asked = { to, name: this.name.trim() }
    if (!asked.name || (this.#asked?.to === to && this.#asked.name === asked.name)) return this.#placing
    this.#asked = asked
    // L'un après l'autre : chaque plan remplace celui d'avant dans le cœur, et seul le dernier demandé compte.
    return (this.#placing = this.#placing.then(async () => {
      if (this.#asked !== asked) return
      const isPlaced = await this.#try(async () => void (this.plan = await this.#ws.api.importPlace({ plan: this.plan.id, ...to, name: asked.name })))
      if (!isPlaced && this.#asked === asked) this.#asked = null
    }))
  }

  /** Un refus laisse le plan à l'écran : rien n'a été écrit. */
  async apply() {
    if (this.isBusy || !this.name.trim()) return
    this.isBusy = true
    await this.place()
    if (this.#asked)
      await (this.#applying = this.#try(async () => {
        // Le dialogue du système refermé sans choix rend `null`.
        const result = await this.#ws.api.importApply({ plan: this.plan.id })
        if (result) await this.#arrive(result)
      }))
    this.progress = null
    this.isBusy = false
  }

  /** Arrête l'écriture : il n'en reste rien, et le plan est encore là. Trop tard, l'import vient de finir et s'annule. */
  async stop() {
    if (!this.progress || this.isStopping) return
    this.isStopping = true
    const kept = await this.#ws.attempt(this.#ws.api.importUndo({ plan: this.plan.id }))
    await this.#applying
    if (kept) {
      // Fini de justesse : ses fichiers sont repartis, son rapport n'a plus rien à dire.
      if (this.result) await this.#undone(this.result, new Set(), kept)
      else this.#ws.say('ui.import.undone')
    }
    this.isStopping = false
  }

  async #arrive(result: ImportResult) {
    this.result = result
    this.#ws.lastImport = this
    // Dans son propre titre, un lecteur d'écran ne l'entendrait pas.
    if (this.#isShown) this.#ws.dialogs.announce(t('ui.import.done_title'))
    else this.#ws.say('ui.import.done_title')
    await this.#ws.loadTree(result.collection)
    if (this.plan.kind === 'postmanCollection') reveal(this.#ws, result.collection, this.#holder(result))
  }

  /** Refermé pendant l'écriture, le dialogue ne peut plus rien dire : la barre d'état prend le relais. */
  get #isShown() {
    const { sheet } = this.#ws
    return sheet?.kind === 'import' && sheet.importing === this
  }

  /** Dossier qui a reçu l'import : la collection neuve, sinon celui que porte son nom. */
  #holder({ lines }: ImportResult): RelPath {
    const { collection, parent } = this.to
    const depth = collection === null ? 0 : parent.split('/').filter(Boolean).length + 1
    return (lines.find(({ target }) => target)?.target ?? '').split('/').slice(0, depth).join('/')
  }

  async undo() {
    const { result } = this
    if (!result || this.isBusy) return
    this.isBusy = true
    await this.#try(async () => {
      // Une frappe en attente compte comme une modification : Rust doit la connaître avant de choisir quoi garder.
      await this.#ws.documents.flushAll().catch(() => {})
      const before = this.#files(result.collection)
      await this.#undone(result, before, await this.#ws.api.importUndo({ plan: this.plan.id }))
    })
    this.isBusy = false
  }

  async #undone(result: ImportResult, before: Set<RelPath>, kept: Array<RelPath>) {
    await this.#leave(result, before, new Set(kept))
    this.#ws.lastImport = null
    this.kept = kept
    if (!kept.length && this.#isShown) this.#ws.sheet = null
    this.#ws.say(kept.length ? 'ui.import.undone_partly' : 'ui.import.undone')
  }

  /** Ce que l'arbre de cette collection contient à cet instant. */
  #files = (collection: CollectionId) => new Set((this.#ws.trees.get(collection) ?? []).map(({ path }) => path))

  /**
   * Ferme ce qui n'existe plus : onglets, et la collection si l'import l'avait créée et que rien n'y reste. Un élément
   * rangé ailleurs depuis n'a plus le chemin du rapport : on ferme aussi ce que l'annulation a retiré de l'arbre.
   */
  async #leave({ collection, lines }: ImportResult, before: Set<RelPath>, kept: Set<RelPath>) {
    const isGone = this.to.collection === null && !kept.size
    const created = new Set(lines.map(({ target }) => target))
    if (!isGone) await this.#ws.loadTree(collection)
    const now = this.#files(collection)
    const isRemoved = (path: RelPath) => !kept.has(path) && (created.has(path) || (before.has(path) && !now.has(path)))
    for (const { doc, path } of this.#ws.tabs.inside(collection)) if (isGone || (path !== null && isRemoved(path))) await this.#ws.discard(doc)
    if (isGone) forgetCollection(this.#ws, collection)
  }

  async #try(command: () => Promise<void>): Promise<boolean> {
    this.failure = null
    try {
      await command()
    } catch (reason) {
      const failure = failureOf(reason)
      // Demandé par `stop`, qui le dit.
      if (failure.code === 'ui.cancelled') return false
      this.failure = failure
      if (!this.#isShown) this.#ws.dialogs.fail(failureText(this.failure))
    }
    return this.failure === null
  }
}

const isOpen = ({ state }: Collection) => state.type !== 'loading' && state.type !== 'unreachable'

/** Choix du fichier dans le dialogue du système, puis son plan. */
export async function startImport(ws: Workspace, asked?: Destination) {
  const to = asked ?? { collection: null, parent: '' }
  const plan = await ws.attempt(ws.api.importPick(to))
  if (!plan) return
  // Lire un plan de 10 000 lignes, puis monter le rapport : d'un coup, la page serait retenue plus de 50 ms.
  await new Promise((done) => setTimeout(done))
  const importing = new Importing(ws, plan, to)
  // Un environnement seul dans une collection neuve ne servirait à aucune requête : celle que l'on regarde le reçoit.
  const shown = ws.collectionOf(ws.doc)
  if (!asked && plan.kind === 'postmanEnvironment' && shown && isOpen(shown)) await importing.place({ collection: shown.id, parent: '' })
  ws.sheet = { kind: 'import', importing }
}

/** Le dernier import, tant que sa collection est ouverte. */
export const lastImport = (ws: Workspace) => (ws.lastImport && ws.collections.some(({ id }) => id === ws.lastImport?.result?.collection) ? ws.lastImport : null)

export function showLastImport(ws: Workspace) {
  const importing = lastImport(ws)
  if (importing) ws.sheet = { kind: 'import', importing }
}

/** Dossiers où ranger l'import ; un environnement n'a pas de dossier. */
export function destinations(ws: Workspace, isEnvironment: boolean) {
  const open = new Set(ws.collections.filter(isOpen).map(({ id }) => id))
  const rows = ws.rows.filter((row) => (row.kind === 'collection' || (row.kind === 'folder' && !isEnvironment)) && open.has(row.collection))
  return [
    { id: '', label: t('ui.import.new_collection'), icon: 'plus' as const, to: { collection: null, parent: '' } },
    ...rows.map((row) => ({ id: rowKey(row.collection, row.path), label: row.name, icon: row.kind === 'collection' ? ('collection' as const) : ('folder' as const), level: row.level, to: { collection: row.collection, parent: row.path } })),
  ]
}
