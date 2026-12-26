/** Annulations d'un tableau. `print` : ce qui fait que deux états sont les mêmes. */
export class History<State> {
  #print: (state: State) => string
  #past: Array<State> = []
  #future: Array<State> = []
  /** Dernier état écrit d'ici, et geste qui l'a produit. */
  #known = ''
  #gesture = ''

  constructor(print: (state: State) => string) {
    this.#print = print
  }

  /** `gesture` : deux changements de suite du même geste s'annulent ensemble ; vide : toujours à part. */
  record(before: State, after: State, gesture = '') {
    const isSame = this.#isOurs(before) && gesture !== '' && gesture === this.#gesture
    if (!isSame) this.#past.push(before)
    this.#future = []
    this.#gesture = gesture
    this.#known = this.#print(after)
  }

  /** Plus rien à rendre : ces états portaient une valeur qui ne doit pas revenir. */
  clear() {
    this.#past.length = 0
    this.#future.length = 0
    this.#gesture = ''
  }

  undo = (now: State) => this.#travel(now, this.#past, () => this.#future)
  redo = (now: State) => this.#travel(now, this.#future, () => this.#past)

  /** L'état a changé hors d'ici (adresse retouchée, fichier relu) : y revenir effacerait ce changement. */
  #isOurs(now: State): boolean {
    if (this.#past.length + this.#future.length === 0 || this.#print(now) === this.#known) return true
    this.clear()
    return false
  }

  #travel(now: State, from: Array<State>, to: () => Array<State>): State | null {
    const next = this.#isOurs(now) ? from.pop() : undefined
    if (!next) return null
    to().push(now)
    this.#gesture = ''
    this.#known = this.#print(next)
    return next
  }
}
