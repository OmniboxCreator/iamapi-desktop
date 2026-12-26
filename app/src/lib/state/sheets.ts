// Fenêtres de l'application elle-même : réglages, cookies, import. Une seule à la fois, au-dessus de la requête.

import type { CollectionId } from '../api'
import { hostOf } from '../exchange'
import { proxyFocus, type Field, type Section } from '../settings'
import type { OpenDocument } from './documents.svelte'
import type { Importing } from './importing.svelte'
import type { Workspace } from './workspace.svelte'

export type Sheet =
  /** `field` : celui qui reçoit le focus. */
  | { kind: 'settings'; section: Section; field: Field | null }
  /** `jar` : collection du bocal, `null` pour les requêtes sans collection. `site` : filtre de départ. */
  | { kind: 'cookies'; jar: CollectionId | null; site: string }
  | { kind: 'import'; importing: Importing }

export function showSettings(ws: Workspace, section: Section = 'look', field: Field | null = null) {
  ws.sheet = { kind: 'settings', section, field }
}
/** Après une erreur `net.proxy_…`, sur le champ qu'elle met en cause. */
export const showProxy = (ws: Workspace, code: string) => showSettings(ws, 'proxy', proxyFocus(code))

/** Le bocal de la requête affichée ; `address` : celle d'un envoi, pour n'en montrer que le site. */
export function showCookies(ws: Workspace, doc: OpenDocument | null = ws.doc, address = '') {
  const jar = doc ? doc.collection : (ws.collection?.id ?? null)
  ws.sheet = { kind: 'cookies', jar, site: hostOf(address).replace(/:\d+$/, '') }
}
