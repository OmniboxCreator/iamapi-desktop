// Glisser un élément de l'arbre : où il irait, défilement au bord, dossier qui s'ouvre sous le pointeur.

import { t } from '../i18n.svelte'
import { type Drop, dropOn, type Refusal, type TreeRow } from '../tree'
import { dropItem } from './items'
import type { Workspace } from './workspace.svelte'

/** Bande du haut et du bas où l'arbre défile, et vitesse au bord, en pixels par image. */
const EDGE = { size: 36, speed: 12 }
const OPEN_AFTER_MS = 600

export class TreeDrag {
  moved = $state.raw<TreeRow | null>(null)
  /** Ligne sous le pointeur, et ce qui arriverait en lâchant là. `null` : rien ne changerait. */
  over = $state.raw<{ key: string; place: Drop | Refusal | null } | null>(null)
  #ws: Workspace
  #rows: Array<TreeRow> = []
  #spot = ''
  #speed = 0
  #frame = 0
  #opening: { key: string; timer: ReturnType<typeof setTimeout> } | null = null

  constructor(ws: Workspace) {
    this.#ws = ws
  }

  /** `label` : étiquette hors de l'écran, que le geste emporte. */
  start(row: TreeRow, event: DragEvent, label: HTMLElement) {
    // La collection est un dossier choisi par l'utilisateur : elle ne se range pas dans une autre.
    if (!row.path) return event.preventDefault()
    this.moved = row
    this.#rows = this.#ws.rows
    event.dataTransfer!.effectAllowed = 'move'
    // WebKit ne commence pas un glisser sans donnée.
    event.dataTransfer!.setData('text/plain', row.name)
    // Une étiquette à côté du pointeur : sous WebKitGTK, l'image de la ligne entière est opaque et couvre le trait de dépôt.
    label.textContent = row.name
    event.dataTransfer!.setDragImage(label, -16, -12)
  }

  /** `target` : ligne sous le pointeur ; `share` : hauteur dans cette ligne, de 0 à 1. */
  move(event: DragEvent, target: TreeRow | undefined, share: number, scroller: HTMLElement) {
    if (!this.moved) return
    this.#scroll(event, scroller)
    // `dragover` revient sans cesse : ne chercher la place que si elle a pu changer. `dropOn` coupe la ligne en sixièmes.
    const spot = target ? `${target.key} ${target.expanded} ${Math.floor(share * 6)}` : ''
    if (spot !== this.#spot) {
      this.#spot = spot
      this.over = target ? { key: target.key, place: dropOn(this.#rows, this.moved, target, share) } : null
    }
    const place = this.over?.place ?? null
    this.#openLater(target, place)
    if (place && 'refused' in place) {
      event.dataTransfer!.dropEffect = 'none'
      return
    }
    event.dataTransfer!.dropEffect = 'move'
    event.preventDefault()
  }

  async drop(event: DragEvent) {
    event.preventDefault()
    const [moved, place] = [this.moved, this.over?.place]
    this.stop()
    return moved && place && !('refused' in place) ? dropItem(this.#ws, moved, place) : null
  }

  /** Fin du geste, lâché ou non. Un refus se dit : le curseur seul n'explique rien. */
  end() {
    const place = this.over?.place
    if (this.moved && place && 'refused' in place) this.#ws.dialogs.fail(t(place.refused, { name: this.moved.name }))
    this.stop()
  }

  /** Le pointeur a quitté l'arbre, le geste continue. */
  leave() {
    this.over = null
    this.#spot = ''
    this.#speed = 0
    this.#openLater(undefined, null)
  }

  stop() {
    this.leave()
    this.moved = null
  }

  #openLater(target: TreeRow | undefined, place: Drop | Refusal | null) {
    const key = target?.expanded === false && place && 'mark' in place && place.mark === 'inside' ? target.key : ''
    if (this.#opening?.key === key) return
    clearTimeout(this.#opening?.timer)
    this.#opening = key ? { key, timer: setTimeout(() => this.#ws.layout.expanded.add(key), OPEN_AFTER_MS) } : null
  }

  /** `dragover` ne revient pas toujours quand le pointeur s'arrête : le défilement a sa propre horloge. */
  #scroll({ clientY }: DragEvent, scroller: HTMLElement) {
    const { top, bottom } = scroller.getBoundingClientRect()
    const inside = Math.min(clientY - top, bottom - clientY)
    const strength = Math.max(0, 1 - inside / EDGE.size)
    this.#speed = strength * EDGE.speed * (clientY - top < bottom - clientY ? -1 : 1)
    if (!this.#speed || this.#frame) return
    const step = () => {
      scroller.scrollTop += this.#speed
      this.#frame = this.#speed ? requestAnimationFrame(step) : 0
    }
    this.#frame = requestAnimationFrame(step)
  }
}
