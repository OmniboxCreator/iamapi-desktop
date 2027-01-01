// Volets de la fenêtre, dans l'ordre de F6, et focus qui ne se perd pas. Chaque volet porte `data-zone`.

const ZONES = ['tree', 'address', 'home', 'request', 'response'] as const

export const zoneOf = (element: Element | null) => element?.closest<HTMLElement>('[data-zone]')?.dataset.zone ?? ''

const EDITOR = '.cm-content'
const CHOSEN_TAB = '[role=tab][aria-selected=true]'
/** Élément où se poser en arrivant dans un volet : le premier trouvé, dans cet ordre et non dans celui de la page. */
const ENTRIES: Record<string, Array<string>> = {
  tree: ['[role=treeitem][tabindex="0"]'],
  tabs: [CHOSEN_TAB],
  address: ['input', 'button'],
  home: ['input', 'button'],
  request: [CHOSEN_TAB, EDITOR, 'button'],
  response: [CHOSEN_TAB, '[role=listbox]'],
}

const paneOf = (zone: string) => document.querySelector<HTMLElement>(`[data-zone="${zone}"]`)
function entryOf(zone: string): HTMLElement | null {
  const pane = paneOf(zone)
  for (const selector of ENTRIES[zone] ?? ['button']) {
    const found = pane?.querySelector<HTMLElement>(selector)
    if (found) return found
  }
  return null
}

export const focusAddress = () => entryOf('address')?.focus()
/** Là où l'on écrit : l'adresse, sinon le volet choisi ou le texte du fichier. */
export const focusDocument = () => (paneOf('address')?.querySelector('input') ?? entryOf('request'))?.focus()

export function movePane(step: -1 | 1) {
  const from = ZONES.indexOf(zoneOf(document.activeElement) as (typeof ZONES)[number])
  for (let i = 1; i <= ZONES.length; i++) {
    const start = from < 0 && step < 0 ? ZONES.length : from
    const zone = ZONES[(start + step * i + ZONES.length * 2) % ZONES.length]!
    const target = entryOf(zone) ?? paneOf(zone)
    if (target) return target.focus()
  }
}

type Place = { element: Element; zone: string; isEditor: boolean }

/** Même endroit dans ce qui a remplacé l'ancien contenu ; sinon là où la requête se saisit. */
function successor({ zone, isEditor }: Place): HTMLElement | null | undefined {
  const editor = isEditor ? paneOf(zone)?.querySelector<HTMLElement>(EDITOR) : null
  const same = editor ?? entryOf(zone)
  // Pendant un envoi, le volet de la réponse n'a pas encore ses onglets : l'attendre.
  if (same || (zone === 'response' && paneOf(zone))) return same
  return entryOf('address') ?? entryOf('home')
}

/**
 * Un élément qui disparaît avec le focus (bouton remplacé, onglet fermé, bandeau réglé) le laisserait à la page : au
 * clavier, on perdrait sa place. Il passe à ce qui lui succède au même endroit, dès que cela existe : un document peut
 * se lire encore. Rend de quoi tout débrancher.
 */
export function keepFocus(): () => void {
  let last: Place | null = null
  /** Volet, ou zone principale, qui tient le focus en attendant son contenu. */
  let waiting: Element | null = null
  const stop = new AbortController()

  document.addEventListener(
    'focusin',
    ({ target }) => {
      const element = target as Element
      if (element === waiting) return
      waiting = null
      // Un dialogue ou un menu rend lui-même le focus à ce qui l'avait avant lui.
      if (!element.closest('dialog, [role=menu]')) last = { element, zone: zoneOf(element), isEditor: element.matches(EDITOR) }
    },
    { signal: stop.signal },
  )
  // Un clic dans le vide retire le focus exprès.
  document.addEventListener(
    'pointerdown',
    ({ target }) => {
      if (!(target as Element).closest('button, input, textarea, label, [tabindex], [contenteditable]')) last = null
    },
    { capture: true, signal: stop.signal },
  )

  const observer = new MutationObserver(() => {
    const { activeElement, body } = document
    if (activeElement !== body && activeElement !== waiting) return
    // Celui du dessus, quand une question se pose sur un dialogue.
    const dialog = [...document.querySelectorAll('dialog[open]')].at(-1)
    if (dialog) return (dialog.querySelector<HTMLElement>('[data-first]:not(:disabled)') ?? dialog.querySelector<HTMLElement>(':is(input, button):not(:disabled)'))?.focus()
    if (!last || last.element.isConnected) return
    const next = successor(last)
    if (next) return next.focus()
    waiting = paneOf(last.zone) ?? document.querySelector('main')
    if (waiting !== activeElement) (waiting as HTMLElement | null)?.focus()
  })
  observer.observe(document.body, { childList: true, subtree: true })
  stop.signal.addEventListener('abort', () => observer.disconnect())
  return () => stop.abort()
}

/** Champs où le menu du système (couper, coller) a un sens. */
export const isText = (element: Element | null) => Boolean(element?.closest('input, textarea, [contenteditable=true]'))

/** Éditeur où Tab met en retrait : Échap y libère d'abord Tab. */
export const isEditor = (element: Element | null) => element?.matches(`${EDITOR}[contenteditable=true]:not([aria-readonly=true])`) ?? false
