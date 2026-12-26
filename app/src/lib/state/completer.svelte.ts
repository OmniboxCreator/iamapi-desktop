// Liste de complétion : une seule à l'écran, pour tous les champs et les éditeurs. Le focus ne quitte jamais le champ : la
// liste se parcourt au clavier par `aria-activedescendant` (motif « combobox »), et un clic n'y prend pas le focus.

import type { Variable } from '../api'
import { type Caret, caretOf, placeOf, replaceText } from '../caret'
import { matching, openReference, suggestions } from '../complete'

export type Option = { text: string; variable: Variable | null }
export type Completion = {
  options: Array<Option>
  /** Trouvés, mais pas montrés : affiner vaut mieux que défiler. */
  hidden: number
  /** `-1` : rien n'est choisi, Entrée et Tab gardent leur effet habituel. */
  active: number
  anchor: DOMRect
}
type Target = { element: HTMLElement; from: number; to: number; isReference: boolean }

/** Au-delà, dessiner la liste à chaque lettre se sentirait sur une machine lente : 16 ms à 50 lignes, 9 à 20. */
const LIMIT = 20
const MODIFIERS = new Set(['Control', 'Alt', 'AltGraph', 'Shift', 'Meta'])
export const LIST_ID = 'completion'
export const optionId = (rank: number) => `${LIST_ID}-${rank}`

export class Completer {
  shown = $state.raw<Completion | null>(null)
  #target: Target | null = null
  /** Référence refermée par Échap : elle ne se rouvre pas à la lettre suivante. */
  #dismissed: { element: HTMLElement; from: number } | null = null
  /** Une référence est ouverte, et les variables se lisent encore. */
  #isEarly = false
  #variables: () => ReadonlyMap<string, Variable> | null
  #announce: (option: Option) => void

  /** `announce` : choix à dire autrement, quand le champ ne peut pas porter `aria-activedescendant`. */
  constructor(variables: () => ReadonlyMap<string, Variable> | null, announce: (option: Option) => void) {
    this.#variables = variables
    this.#announce = announce
  }

  /** Après une frappe. `isAsked` : demandée par une touche, même sans rien de tapé. */
  refresh(element: Element | null, isAsked = false) {
    this.#isEarly = false
    const caret = caretOf(element)
    const found = caret && (this.#reference(caret, isAsked) ?? this.#suggested(caret, isAsked))
    if (!found) this.#dismissed = null
    if (!found?.options.length) return this.close()
    const { target, options, active } = found
    const isDismissed = this.#dismissed?.element === target.element && this.#dismissed.from === target.from
    if (isDismissed && !isAsked) return this.close()
    this.#dismissed = null
    if (this.#target?.element !== target.element) this.#mark(null)
    this.#target = target
    this.shown = { options: options.slice(0, LIMIT), hidden: Math.max(0, options.length - LIMIT), active, anchor: placeOf(target.element, target.from) }
    this.#mark(this.shown)
  }

  /** Les variables viennent d'être lues : ouvrir la liste que l'on attendait. */
  arrived(element: Element | null) {
    if (this.#isEarly) this.refresh(element)
  }

  /** Le curseur a bougé sans rien taper : la liste ne reste que s'il est encore au même endroit. */
  follow(element: Element | null) {
    if (!this.shown) return
    const caret = caretOf(element)
    const reference = caret && openReference(caret.text, caret.caret)
    if (!caret || !this.#target || caret.element !== this.#target.element) return this.close()
    if (this.#target.isReference && (!reference || caret.base + reference.from !== this.#target.from)) this.close()
  }

  #reference({ element, text, caret, base }: Caret, isAsked: boolean) {
    const variables = this.#variables()
    const open = openReference(text, caret)
    this.#isEarly = !variables && open !== null
    if (!variables || (!open && (!isAsked || element.dataset.suggest))) return null
    const { from, to, typed } = open ?? { from: caret, to: caret, typed: '' }
    const options = matching(variables, typed).map((variable): Option => ({ text: `{{${variable.name}}}`, variable }))
    // Deux accolades disent déjà ce que l'on veut : le premier nom est choisi d'avance.
    return { target: { element, from: base + from, to: base + to, isReference: true }, options, active: 0 }
  }

  #suggested({ element, text }: Caret, isAsked: boolean) {
    const kind = element.dataset.suggest
    if (!kind || (!text && !isAsked) || text.includes('{{')) return null
    const options = suggestions(kind, text).map((suggestion): Option => ({ text: suggestion, variable: null }))
    return { target: { element, from: 0, to: text.length, isReference: false }, options, active: -1 }
  }

  /** Vrai si la touche est prise : elle ne doit alors rien faire d'autre. */
  press(event: KeyboardEvent): boolean {
    // Tenir AltGr pour écrire `{` répète Ctrl et Alt sous Windows : une touche de fonction seule ne referme rien.
    if (event.isComposing || event.altKey || event.metaKey || MODIFIERS.has(event.key)) return false
    if (!this.shown) return this.#mayOpen(event)
    const { options, active } = this.shown
    if (event.ctrlKey) {
      // Ctrl+Entrée envoie ce qui est écrit, liste ouverte ou non.
      this.close()
      return false
    }
    const last = options.length - 1
    const moves: Record<string, number> = { ArrowDown: active >= last ? 0 : active + 1, ArrowUp: active <= 0 ? last : active - 1, PageDown: Math.min(last, active + 8), PageUp: Math.max(0, active - 8) }
    const next = moves[event.key]
    if (next !== undefined) this.#choose(next)
    else if (event.key === 'Escape') this.#dismiss()
    else if ((event.key === 'Enter' || (event.key === 'Tab' && !event.shiftKey)) && active >= 0) this.accept(active)
    else {
      if (event.key === 'Enter' || event.key === 'Tab') this.close()
      return false
    }
    return true
  }

  #mayOpen(event: KeyboardEvent): boolean {
    const element = event.target as HTMLElement
    const isSpace = event.ctrlKey && event.code === 'Space'
    const isDown = !event.ctrlKey && !event.shiftKey && event.key === 'ArrowDown' && Boolean(element.dataset?.suggest) && element.dataset.suggest !== 'none'
    if (!isSpace && !isDown) return false
    this.refresh(element, true)
    if (isDown && this.shown) this.#choose(0)
    return this.shown !== null
  }

  accept(rank: number) {
    const option = this.shown?.options[rank]
    const target = this.#target
    this.close()
    if (option && target?.element.isConnected) replaceText(target.element, target.from, target.to, option.text)
  }

  #dismiss() {
    const { element, from } = this.#target!
    this.close()
    this.#dismissed = { element, from }
  }

  close() {
    if (!this.shown) return
    this.#mark(null)
    this.#target = null
    this.shown = null
  }

  #choose(active: number) {
    this.shown = { ...this.shown!, active }
    this.#mark(this.shown)
  }

  /** Le champ dit lui-même qu'une liste est ouverte et ce qui y est choisi. */
  #mark(shown: Completion | null) {
    const element = this.#target?.element
    if (!element) return
    const isPassword = (element as HTMLInputElement).type === 'password'
    if (isPassword && shown && shown.active >= 0) this.#announce(shown.options[shown.active]!)
    if (isPassword) return
    if (element instanceof HTMLInputElement) element.setAttribute('aria-expanded', String(shown !== null))
    if (shown) element.setAttribute('aria-controls', LIST_ID)
    else element.removeAttribute('aria-controls')
    if (shown && shown.active >= 0) element.setAttribute('aria-activedescendant', optionId(shown.active))
    else element.removeAttribute('aria-activedescendant')
  }
}

/** Branche la liste sur toute la page. Rend de quoi tout débrancher. */
export function followCompletion(completer: Completer): () => void {
  const stop = new AbortController()
  const on = <Name extends keyof DocumentEventMap>(name: Name, listener: (event: DocumentEventMap[Name]) => void, capture = true) =>
    document.addEventListener(name, listener, { capture, signal: stop.signal })
  const isInList = (target: EventTarget | null) => Boolean((target as Element | null)?.closest?.(`#${LIST_ID}`))

  // D'après le texte, jamais d'après la touche : `{` est AltGr sur un clavier français. Rien pendant une composition.
  on('input', (event) => !(event as InputEvent).isComposing && event.target instanceof HTMLInputElement && completer.refresh(event.target), false)
  on('compositionend', ({ target }) => target instanceof HTMLInputElement && completer.refresh(target), false)
  on('keydown', (event) => {
    if (!completer.press(event)) return
    event.preventDefault()
    event.stopPropagation()
  })
  on('selectionchange', () => completer.follow(document.activeElement))
  on('focusout', () => completer.close())
  on('pointerdown', ({ target }) => !isInList(target) && completer.close())
  on('scroll', ({ target }) => completer.shown && !isInList(target) && completer.refresh(document.activeElement))
  addEventListener('resize', () => completer.close(), { signal: stop.signal })
  return () => stop.abort()
}
