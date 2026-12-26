const HIDE_AFTER_MS = 30_000

/** Valeur montrée sur un geste. Se remasque après 30 s ; l'appelant la masque aussi quand la fenêtre perd le focus. */
export class Revealed<Value> {
  value = $state.raw<Value | null>(null)
  #timer: ReturnType<typeof setTimeout> | undefined
  /** Dernier geste : une valeur demandée avant un masquage n'a plus le droit de s'afficher. */
  #gesture = 0

  hide = () => {
    clearTimeout(this.#timer)
    this.#gesture++
    this.value = null
  }

  async toggle(read: () => Promise<Value | null>) {
    if (this.value !== null) return this.hide()
    const mine = ++this.#gesture
    const value = await read()
    if (mine !== this.#gesture) return
    this.value = value
    this.#timer = setTimeout(this.hide, HIDE_AFTER_MS)
  }
}
