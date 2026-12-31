// Variables, depuis le champ où l'on tape : modifier une valeur, ou donner un nom à ce qui est sélectionné.

import type { Variable, VariableTarget } from '../api'
import { failureOf } from '../api/failure'
import { type Selected, selectionOf, variableAt } from '../caret'
import { failureText, t } from '../i18n.svelte'
import { placeholders } from '../template'
import { freshVariables, targetFor, targetName } from './actions'
import { showSettings } from './sheets'
import type { OpenDocument } from './documents.svelte'
import type { Workspace } from './workspace.svelte'

/** `variable` : `null` si elle n'est déclarée nulle part ; `target` : où écrire sa valeur. */
type Edited = { kind: 'edit'; doc: OpenDocument; name: string; variable: Variable | null; target: VariableTarget }
export type Naming = Edited | { kind: 'extract'; doc: OpenDocument; selected: Selected }

/**
 * Ouvre le dialogue d'une valeur, d'après une table relue à l'instant. Absente ou illisible, la variable y passerait pour vide, et
 * enregistrer ce vide effacerait la vraie valeur du fichier ; d'avant un geste, elle s'écrirait là où rien n'est plus.
 */
export async function editVariable(ws: Workspace, name: string) {
  const { doc } = ws
  if (!doc) return
  ws.popups.tip = null
  let variables: ReadonlyMap<string, Variable>
  try {
    variables = await freshVariables(ws, doc)
  } catch (reason) {
    return ws.dialogs.fail(t('ui.variables.unreadable', { reason: failureText(failureOf(reason)) }))
  }
  if (ws.doc !== doc) return
  const variable = variables.get(name) ?? null
  if (variable?.origin.level === 'global') return showSettings(ws, 'sending', 'globalVariables')
  if (variable?.origin.level === 'session') return ws.dialogs.fail(t('ui.variables.by_script', { name }))
  const target = variable ? variable.origin.path : targetFor(ws, doc, null)
  if (target === null && doc.content.type !== 'value') return ws.dialogs.fail(t('ui.variables.as_text'))
  ws.naming = { kind: 'edit', doc, name, variable, target }
}

/** Pourquoi ce nom ne convient pas à une nouvelle variable. Déjà pris, il changerait la valeur d'un autre champ, ou resterait caché derrière elle. */
export async function nameRefusal(ws: Workspace, doc: OpenDocument, name: string): Promise<string> {
  if (!isName(name)) return t('ui.extract.bad_name')
  const taken = (await freshVariables(ws, doc)).get(name)
  return taken ? t('ui.extract.taken', { name, place: targetName(ws, taken.origin) }) : ''
}

/** F2, ou la bulle : agit sur la sélection, sinon sur la variable où est le curseur. */
export function nameHere(ws: Workspace) {
  const element = document.activeElement
  const selected = selectionOf(element)
  const name = selected ? null : variableAt(element)
  if (name) return editVariable(ws, name)
  if (!ws.doc || !selected?.text.trim()) return
  if (isCut(selected.text)) return ws.say('ui.extract.cut')
  ws.popups.tip = null
  ws.naming = { kind: 'extract', doc: ws.doc, selected }
}

/** La sélection coupe une référence en deux : ni l'un ni l'autre morceau ne voudrait dire quelque chose. */
export const isCut = (text: string) => /\{\{|\}\}/.test(placeholders(text).reduceRight((left, { start, end }) => left.slice(0, start) + left.slice(end), text))

/** Un point y désignerait un champ de la valeur (`compte.nom`), et `$` ouvre les noms réservés. */
export const isName = (name: string) => /^[^\s{}$.][^\s{}.]*$/.test(name)

/** Niveaux où déclarer une variable que ce document verrait, du plus proche au plus général. */
export function levelsOf(ws: Workspace, doc: OpenDocument): Array<VariableTarget> {
  const collection = ws.collectionOf(doc)
  const folders = (ws.trees.get(collection?.id ?? '') ?? []).filter((node) => node.kind === 'folder' && doc.path?.startsWith(`${node.path}/`)).map((node) => node.path)
  const environment = ws.environmentOf(doc)?.path
  return [
    // Ouvert en texte, ses variables s'y écrivent à la main.
    ...(doc.content.type === 'value' ? [null] : []),
    ...folders.reverse(),
    ...(environment && environment !== doc.path ? [environment] : []),
    ...(collection && doc.kind !== 'collection' ? [''] : []),
  ]
}
