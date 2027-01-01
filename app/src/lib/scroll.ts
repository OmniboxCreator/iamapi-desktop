import type { Workspace } from './state/workspace.svelte'

/** Retrouve le défilement d'un volet en revenant sur le même document et le même onglet. */
export const keepScroll = (ws: Workspace, key: string) => (pane: HTMLElement) => {
  pane.scrollTop = Number(ws.kept.get(`${key} scroll`) ?? 0)
  const save = () => ws.kept.set(`${key} scroll`, pane.scrollTop)
  pane.addEventListener('scroll', save, { passive: true })
  return () => pane.removeEventListener('scroll', save)
}

/** Bande du haut et du bas où une liste défile sous ce qu'on y glisse, et vitesse au bord, en pixels par image. */
const EDGE = { size: 36, speed: 12 }

/** `dragover` ne revient pas toujours quand le pointeur s'arrête : le défilement a sa propre horloge. */
export class EdgeScroll {
  #speed = 0
  #frame = 0

  follow(y: number, scroller: HTMLElement) {
    const { top, bottom } = scroller.getBoundingClientRect()
    const inside = Math.min(y - top, bottom - y)
    const strength = Math.max(0, 1 - inside / EDGE.size)
    this.#speed = strength * EDGE.speed * (y - top < bottom - y ? -1 : 1)
    if (!this.#speed || this.#frame) return
    const step = () => {
      scroller.scrollTop += this.#speed
      this.#frame = this.#speed ? requestAnimationFrame(step) : 0
    }
    this.#frame = requestAnimationFrame(step)
  }

  stop() {
    this.#speed = 0
  }
}
