// Disposition de la fenêtre et session, retrouvées au redémarrage.

import { SvelteSet } from 'svelte/reactivity'
import type { CollectionId, RelPath, ResponseFormat, ResponsePosition, Session } from '../api'
import { relocated, rowKey } from '../tree'
import type { Tabs } from './tabs.svelte'

export const TREE_WIDTH = { min: 180, max: 480, usual: 268, small: 226 }
/** En dessous, la maquette resserre la fenêtre. */
export const SMALL_WINDOW = 1240
const SAVE_DELAY_MS = 500

export class Layout {
  /** Réglée par l'utilisateur ; `null` : d'après la fenêtre. */
  treeWidth = $state<number | null>(null)
  position = $state<ResponsePosition>('right')
  /** Part de la requête, en pour cent : réponse à droite, puis réponse en bas. */
  shares = $state<[number, number]>([50, 50])
  format = $state<ResponseFormat>('pretty')
  /** Dossiers dépliés, par `rowKey`. */
  readonly expanded = new SvelteSet<string>()

  #save: () => Promise<void>
  #timer: ReturnType<typeof setTimeout> | null = null

  constructor(save: () => Promise<void>) {
    this.#save = save
  }

  treeWidthIn(windowWidth: number) {
    return this.treeWidth ?? (windowWidth <= SMALL_WINDOW ? TREE_WIDTH.small : TREE_WIDTH.usual)
  }

  get share() {
    return this.shares[this.position === 'right' ? 0 : 1]
  }
  set share(value: number) {
    this.shares[this.position === 'right' ? 0 : 1] = value
  }

  restore(session: Session) {
    this.treeWidth = session.treeWidth
    this.position = session.responsePosition
    this.shares = [...session.requestShare]
    this.format = session.responseFormat
    for (const [collection, paths] of Object.entries(session.expanded))
      for (const path of paths) this.expanded.add(rowKey(collection, path))
  }

  /** Dossier renommé ou déplacé : il reste déplié, et ce qu'il contient aussi. */
  relocate(collection: CollectionId, from: RelPath, to: RelPath) {
    for (const key of [...this.expanded]) {
      const [owner, path = ''] = key.split('\n')
      const next = relocated(path, from, to)
      if (owner !== collection || next === path) continue
      this.expanded.delete(key)
      this.expanded.add(rowKey(collection, next))
    }
    this.changed()
  }

  /** À appeler après chaque geste : la session part 500 ms après le dernier. */
  changed() {
    if (this.#timer) clearTimeout(this.#timer)
    this.#timer = setTimeout(() => void this.flush(), SAVE_DELAY_MS)
  }

  async flush() {
    if (this.#timer) clearTimeout(this.#timer)
    this.#timer = null
    await this.#save()
  }

  toSession(tabs: Tabs, collections: ReadonlyArray<CollectionId>): Session {
    const expanded: Record<CollectionId, Array<RelPath>> = Object.fromEntries(collections.map((id) => [id, []]))
    for (const key of this.expanded) {
      const [collection = '', path = ''] = key.split('\n')
      expanded[collection]?.push(path)
    }
    return {
      tabs: tabs.list,
      active: tabs.active,
      expanded,
      treeWidth: this.treeWidth,
      responsePosition: this.position,
      requestShare: [...this.shares],
      responseFormat: this.format,
    }
  }
}
