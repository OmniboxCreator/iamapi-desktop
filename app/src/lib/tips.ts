// Bulle d'une variable, au survol ou quand le curseur de texte est dedans ; et bulle d'un élément `data-tip`, au survol ou
// au clavier. Celle du navigateur (`title`) ignore le clavier et couvre ce qu'il y a dessous ; blanche en thème sombre sous
// Windows, elle est remplacée par la nôtre le temps du survol.

import { untrack } from 'svelte'
import { placeOf, selectionOf, variableAt } from './caret'
import type { Popups } from './state/popups.svelte'
import { placeholders } from './template'

const FIELDS = '.variable-field, .cm-content'

function show(popups: Popups, element: Element | null | undefined) {
  const name = element?.getAttribute('data-variable')
  if (!element || !name) return popups.show(null)
  const anchor = element.getBoundingClientRect()
  popups.show({ kind: 'variable', name, anchor, key: `${name} ${Math.round(anchor.left)} ${Math.round(anchor.top)}` })
}

/** Un texte lisible en entier n'a pas besoin de bulle ; un bouton, toujours. */
const isCut = (element: Element) => element.matches('button') || [element, ...element.children].some((part) => part.scrollWidth > part.clientWidth + 1)

/** `title` des éléments survolés, mis de côté pour que le navigateur ne les montre pas aussi. Ils leur reviennent ensuite. */
const borrowed = new Map<Element, string>()
function borrow(target: Element | null) {
  for (const [element, title] of borrowed) {
    if (target && element.contains(target)) continue
    if (!element.hasAttribute('title')) element.setAttribute('title', title)
    borrowed.delete(element)
  }
  // Le parent aussi : sans celui de l'enfant, c'est le sien qui se montrerait.
  for (let at = target?.closest('[title]'); at; at = at.closest('[title]')) {
    borrowed.set(at, at.getAttribute('title')!)
    at.removeAttribute('title')
  }
}
/** Élément qui a une bulle, là où est le pointeur. */
function toldAt(target: EventTarget | null): HTMLElement | null {
  const under = target instanceof Element ? target : null
  borrow(under)
  for (let at = under; at; at = at.parentElement) if (borrowed.has(at) || at.hasAttribute('data-tip')) return at as HTMLElement
  return null
}

function tell(popups: Popups, element: HTMLElement) {
  const text = borrowed.get(element) || (isCut(element) ? element.dataset.tip : '')
  if (!text) return popups.show(null)
  popups.show({ kind: 'text', text, anchor: element.getBoundingClientRect(), isAbove: element.dataset.tipSide === 'above', key: text })
}

/** Ce qui explique ce champ, s'il est coupé à l'écran : au clavier, rien d'autre ne le montrerait en entier. */
function cutReason(field: Element): HTMLElement | null {
  const ids = (field.getAttribute('aria-describedby') ?? '').split(' ').filter(Boolean)
  return ids.map((id) => document.getElementById(id)).find((element) => element?.dataset.tip && isCut(element)) ?? null
}

/** Variable sous le curseur de texte, dans un champ ou un éditeur. */
function atCaret(): Element | null {
  const focused = document.activeElement
  if (focused instanceof HTMLInputElement && focused.parentElement?.matches('.variable-field')) {
    const caret = focused.selectionStart ?? -1
    const rank = placeholders(focused.value).findIndex(({ start, end }) => caret > start && caret < end)
    return rank < 0 ? null : (focused.parentElement.querySelectorAll('[data-variable]')[rank] ?? null)
  }
  if (!focused?.matches('.cm-content')) return null
  const { anchorNode } = getSelection() ?? {}
  const element = anchorNode instanceof Element ? anchorNode : anchorNode?.parentElement
  return element?.closest('[data-variable]') ?? null
}

/** Ces touches ferment la bulle. La sélection s'annonce jusqu'à 25 ms après la flèche qui les précède : elle ne doit pas la rouvrir. */
const CLOSING = new Set(['F2', 'Escape'])
/** Le pointeur qui ne fait que passer n'ouvre rien. */
const ENTER_MS = 350
/** Temps laissé au pointeur pour aller du mot à sa bulle : une loupe d'écran y oblige. */
const LEAVE_MS = 200

/** Au clavier, la bulle décrit le champ où est le curseur : un lecteur d'écran sait qu'elle existe. */
function describer(): (field: Element | null) => void {
  let described: Element | null = null
  const others = (element: Element) => (element.getAttribute('aria-describedby') ?? '').split(' ').filter((id) => id && id !== 'tip')
  const write = (element: Element, ids: Array<string>) =>
    ids.length ? element.setAttribute('aria-describedby', ids.join(' ')) : element.removeAttribute('aria-describedby')
  return (field) => {
    if (field === described) return
    if (described) write(described, others(described))
    if (field) write(field, [...others(field), 'tip'])
    described = field
  }
}

/** Rend de quoi tout débrancher. */
export function followVariables(popups: Popups): () => void {
  let usesKeyboard = false
  /** Champ où la dernière touche a été frappée, si elle a pu y déplacer le curseur. */
  let typedIn: EventTarget | null = null
  let leaving: ReturnType<typeof setTimeout> | undefined
  let entering: ReturnType<typeof setTimeout> | undefined
  let pointed: Element | null = null
  const describe = describer()
  const stop = new AbortController()
  // `untrack` : un composant qui prend le focus en s'affichant appelle ces écoutes depuis son propre effet, qui dépendrait
  // alors de la bulle et se rejouerait avec elle.
  const on = <Name extends keyof DocumentEventMap>(name: Name, listener: (event: DocumentEventMap[Name]) => void) =>
    document.addEventListener(name, (event) => untrack(() => listener(event)), { capture: true, passive: true, signal: stop.signal })
  const isTip = (target: EventTarget | null) => Boolean((target as Element).closest?.('.tip'))

  const leave = () => {
    clearTimeout(leaving)
    if (popups.tip && !['timings', 'selection'].includes(popups.tip.kind) && !usesKeyboard) leaving = setTimeout(() => popups.show(null), LEAVE_MS)
  }
  /** Vrai si le pointeur est sur un élément qui a sa propre bulle. */
  function point(told: HTMLElement | null): boolean {
    if (told !== pointed) {
      clearTimeout(entering)
      pointed = told
      if (told) entering = setTimeout(() => told.isConnected && tell(popups, told), ENTER_MS)
    }
    return told !== null && popups.tip?.kind === 'text'
  }
  on('pointermove', ({ target, clientX, clientY }) => {
    if (isTip(target)) return clearTimeout(leaving)
    if (point(toldAt(target))) return clearTimeout(leaving)
    // Le champ est posé sur son calque coloré : chercher dessous.
    const isField = Boolean((target as Element).closest?.(FIELDS))
    const variable = isField && document.elementsFromPoint(clientX, clientY).find((element) => element.hasAttribute('data-variable'))
    if (!variable) return leave()
    clearTimeout(leaving)
    show(popups, variable)
  })
  on('keydown', ({ key, target }) => {
    usesKeyboard = true
    typedIn = CLOSING.has(key) ? null : target
  })
  on('focusin', ({ target }) => {
    // D'un menu refermé, le focus revient au bouton qui l'a ouvert : sa bulle resterait à l'écran sans qu'on la demande.
    const told = usesKeyboard ? (target as Element).closest<HTMLElement>('[data-tip]:not([aria-haspopup])') : null
    const reason = usesKeyboard && !told ? cutReason(target as Element) : null
    if (told ?? reason) tell(popups, (told ?? reason)!)
    else if (popups.tip?.kind === 'text') popups.show(null)
    describe(told && popups.tip ? told : null)
  })
  on('pointerdown', ({ target }) => {
    usesKeyboard = false
    clearTimeout(entering)
    // Un clic à côté de son bouton la ferme aussi : ouverte au clavier, elle couvre peut-être ce que l'on visait.
    if (!(target as Element).closest?.('.tip button')) popups.show(null)
  })
  // Une fois le geste fini : une bulle qui suivrait le pointeur gênerait la sélection.
  on('pointerup', ({ target }) => {
    const selected = isTip(target) ? null : selectionOf(document.activeElement)
    if (selected?.text.trim()) popups.show({ kind: 'selection', anchor: placeOf(selected.element, selected.to), key: `selection ${selected.to} ${selected.text}` })
  })
  // Ce qu'on corrige change : la bulle de l'erreur couvrirait le reste pendant qu'on tape.
  on('input', () => popups.tip?.kind === 'text' && popups.show(null))
  // Un champ quitté revient à son début, une image plus tard : rien de ce que décrit la bulle d'un texte n'a bougé pour autant.
  on('scroll', ({ target }) => !(popups.tip?.kind === 'text' && target instanceof HTMLInputElement) && popups.show(null))
  on('selectionchange', () => {
    const field = document.activeElement
    popups.aim = selectionOf(field)?.text.trim() ? 'extract' : variableAt(field) ? 'edit' : null
    if (popups.tip?.kind === 'selection' && popups.aim !== 'extract') popups.show(null)
    if (!usesKeyboard) return
    // Rendu par un dialogue ou un menu, le focus ne demande rien : la bulle couvrirait les onglets du volet.
    const variable = typedIn === field ? atCaret() : null
    if (!variable && popups.tip?.kind === 'text') return
    show(popups, variable)
    describe(popups.tip?.kind === 'variable' ? document.activeElement : null)
  })
  return () => {
    borrow(null)
    stop.abort()
  }
}
