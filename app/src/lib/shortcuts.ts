// Seule table des raccourcis : elle sert à les reconnaître, à les afficher et à `aria-keyshortcuts`.
// Jamais Ctrl+Alt : c'est AltGr sur un clavier français sous Windows.

import { type Key, t } from './i18n.svelte'

export type Shortcut =
  | 'send' | 'cancel' | 'save' | 'new' | 'close' | 'environment' | 'open' | 'search' | 'find' | 'findNext' | 'findPrevious'
  | 'variable' | 'settings' | 'cookies' | 'filter' | 'nextPane' | 'previousPane' | 'layout' | 'zoomIn' | 'zoomOut' | 'zoomReset' | 'tab'

/** `keys` : touches à afficher, noms de `KeyboardEvent.key` ; `aria` : si l'écriture ARIA diffère. */
const TABLE: Record<Shortcut, { keys: Array<string> }> = {
  send: { keys: ['Control', 'Enter'] },
  cancel: { keys: ['Escape'] },
  save: { keys: ['Control', 'S'] },
  new: { keys: ['Control', 'N'] },
  close: { keys: ['Control', 'W'] },
  environment: { keys: ['Control', 'E'] },
  open: { keys: ['Control', 'O'] },
  search: { keys: ['Control', 'K'] },
  find: { keys: ['Control', 'F'] },
  findNext: { keys: ['F3'] },
  findPrevious: { keys: ['Shift', 'F3'] },
  variable: { keys: ['F2'] },
  settings: { keys: ['Control', ','] },
  cookies: { keys: ['Control', 'Shift', 'C'] },
  filter: { keys: ['/'] },
  nextPane: { keys: ['F6'] },
  previousPane: { keys: ['Shift', 'F6'] },
  layout: { keys: ['Control', 'J'] },
  zoomIn: { keys: ['Control', '+'] },
  zoomOut: { keys: ['Control', '-'] },
  zoomReset: { keys: ['Control', '0'] },
  tab: { keys: ['Control', '1…9'] },
}

const LABELS: Partial<Record<string, Key | string>> = {
  Control: 'Ctrl',
  Enter: '↵',
  Escape: 'ui.key.escape',
  Shift: 'ui.key.shift',
  Delete: 'ui.key.delete',
  Alt: 'Alt',
}

/** Touches telles qu'écrites sur le clavier de l'utilisateur. */
export const labels = (keys: Array<string>) =>
  keys.map((key) => {
    const label = LABELS[key] ?? key
    return label.startsWith('ui.') ? t(label as Key) : label
  })
/** Les mêmes, pour un lecteur d'écran, qui ne lit pas toujours « ↵ ». */
export const spoken = (keys: Array<string>) => keys.map((key) => (key === 'Enter' ? t('ui.key.enter') : labels([key])[0]!)).join(' ')
export const keysOf = (shortcut: Shortcut) => TABLE[shortcut].keys
export const ariaOf = (shortcut: Shortcut) => TABLE[shortcut].keys.join('+')
export const hint = (text: string, shortcut: Shortcut) => `${text} (${labels(keysOf(shortcut)).join(' ')})`

type KeyEvent = Pick<KeyboardEvent, 'key' | 'code' | 'ctrlKey' | 'shiftKey' | 'altKey' | 'metaKey'>

const CONTROL: Record<string, Shortcut> = {
  enter: 'send', s: 'save', n: 'new', w: 'close', e: 'environment', o: 'open', k: 'search', f: 'find', j: 'layout', ',': 'settings',
}
const FREE: Record<string, [Shortcut, Shortcut]> = { F3: ['findNext', 'findPrevious'], F6: ['nextPane', 'previousPane'] }

/** Raccourci de cette frappe, et rang de l'onglet pour `tab`. */
export function recognize(event: KeyEvent): { shortcut: Shortcut; tab?: number } | null {
  const { key, code, ctrlKey, shiftKey, altKey, metaKey } = event
  if (altKey || metaKey) return null
  if (!ctrlKey) {
    const pair = FREE[key]
    if (pair) return { shortcut: pair[shiftKey ? 1 : 0] }
    if (key === 'F2' && !shiftKey) return { shortcut: 'variable' }
    if (key === '/') return { shortcut: 'filter' }
    return key === 'Escape' ? { shortcut: 'cancel' } : null
  }
  // Avant les chiffres : sur un clavier français, « - » est la touche du 6, et le zoom passe avant les onglets.
  if (key === '+' || key === '=') return { shortcut: 'zoomIn' }
  if (key === '-') return { shortcut: 'zoomOut' }
  if (shiftKey) return key.toLowerCase() === 'c' ? { shortcut: 'cookies' } : null
  // Par `code` : sur un clavier français, `key` d'un chiffre dépend de Maj.
  const digit = code.match(/^(?:Digit|Numpad)(\d)$/)?.[1]
  if (digit === '0') return { shortcut: 'zoomReset' }
  if (digit) return { shortcut: 'tab', tab: Number(digit) }
  const shortcut = CONTROL[key.toLowerCase()]
  return shortcut ? { shortcut } : null
}
