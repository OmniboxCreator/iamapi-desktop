// Environnements : choisir l'actif, ouvrir leur éditeur, rendre une variable secrète. Changer d'actif est dans `actions.ts`.

import type { FileVariable } from '../api'
import { environmentLook } from '../color'
import { foundAgain } from '../entries'
import { list, plural, t } from '../i18n.svelte'
import { placeOf, readAt, writeAt } from '../places'
import { asPlain, asSecret, chosenVariant, citesOthers, secretsNamed, textOf, variantsOf } from '../variables'
import { freshVariables, secretsHeldBack, selectEnvironment, targetName } from './actions'
import { cancelChoice } from './dialogs.svelte'
import type { OpenDocument } from './documents.svelte'
import { createItem } from './items'
import type { MenuItem } from './popups.svelte'
import type { Workspace } from './workspace.svelte'

/** Menu de l'environnement : passer à un autre, modifier, créer. */
export function showEnvironments(ws: Workspace, anchor: HTMLElement | null) {
  const { collection } = ws
  if (!anchor || !collection) return ws.say('ui.environment.no_collection')
  const edited = collection.environment ?? collection.environments[0]?.path
  const actions: Array<MenuItem> = [
    ...(edited === undefined ? [] : [{ id: 'edit', label: t('ui.environment.edit_all'), icon: 'edit' as const, group: t('ui.environment.manage') }]),
    { id: 'new', label: t('ui.item.new_environment'), icon: 'plus', group: t('ui.environment.manage') },
  ]
  ws.popups.open({
    anchor,
    label: t('ui.environment.label'),
    items: [
      ...collection.environments.map((environment) => ({
        id: environment.path,
        label: environment.name,
        look: environmentLook(environment, ws.scheme),
        checked: environment.path === collection.environment,
        hint: environment.address?.replace(/^\w+:\/\//, ''),
        guard: environment.protected ? t('ui.environment.protected') : undefined,
      })),
      { id: '', label: t('ui.environment.none'), look: environmentLook(null, ws.scheme), checked: collection.environment === null },
      ...actions,
    ],
    pick(id) {
      if (id === 'new') return createItem(ws, collection.id, '', 'environment')
      return id === 'edit' ? ws.open(collection.id, edited!, false) : selectEnvironment(ws, id || null)
    },
  })
}

// ---- Une variable devient secrète, ou cesse de l'être

const own = (doc: OpenDocument) => (readAt(doc.value, placeOf(doc.kind, 'variables')) ?? []) as Array<FileVariable>

/** Le pointeur d'un repère cite le rang de sa ligne, qui change si une autre arrive au-dessus. */
const unmarked = (variable: FileVariable) => JSON.parse(JSON.stringify(variable).replace(/\{\{\$masked:[^}]*\}\}/g, '{{$masked}}')) as FileVariable

/**
 * De quoi remplacer cette ligne plus tard, là où elle sera : le coffre se fait attendre, et un fichier relu entre-temps donne
 * d'autres objets, à d'autres rangs. Faux : elle a changé, ou n'y est plus.
 */
function replacer(ws: Workspace, doc: OpenDocument, variable: FileVariable): (after: FileVariable) => boolean {
  const place = placeOf(doc.kind, 'variables')
  const rank = own(doc).indexOf(variable)
  return (after) => {
    const at = foundAgain(own(doc).map(unmarked), unmarked(variable), rank)
    if (at >= 0) ws.documents.editValue(doc, (file) => writeAt(file, place, (readAt(file, place) as Array<FileVariable>).with(at, after)))
    return at >= 0
  }
}

/** Titre d'une variante, sinon son rang. */
export const variantName = (variable: FileVariable, at: number) => String(variantsOf(variable)[at]?.title ?? '') || t('ui.table.row', { position: at + 1 })

/** La valeur va au coffre, puis le fichier ne garde que la déclaration. Rien ne change si l'un des deux renonce. */
export async function makeSecret(ws: Workspace, doc: OpenDocument, variable: FileVariable) {
  const [name, value] = [String(variable.name ?? '').trim(), textOf(variable)]
  if (!name) return ws.say('ui.variables.name_first')
  if (citesOthers(variable)) return ws.dialogs.fail(t('ui.variables.cites_others', { name }))
  if (secretsNamed(own(doc), name).length) return ws.dialogs.fail(t('ui.variables.secret_twice', { name }))
  const replace = replacer(ws, doc, variable)
  // Le coffre ne garde qu'une valeur : les autres variantes n'auraient plus de place nulle part.
  const others = variantsOf(variable).flatMap((_, at) => (at === chosenVariant(variable) ? [] : [variantName(variable, at)]))
  if (value || others.length) {
    const lost = others.length ? plural('ui.variables.to_vault_lost', others.length, { names: list(others) }) : ''
    const choice = await ws.dialogs.ask({
      title: t('ui.variables.to_vault_title', { name }),
      text: [lost, value && t('ui.variables.to_vault_text')].filter(Boolean).join(' '),
      choices: [cancelChoice(), { id: 'store', label: t('ui.variables.to_vault'), style: 'strong', keys: lost ? undefined : ['Enter'] }],
      initial: lost ? 'cancel' : 'store',
      warning: lost ? 'alert' : undefined,
    })
    if (choice !== 'store' || (value && !(await store(ws, doc, name, value)))) return
  }
  if (!replace(asSecret(variable))) ws.dialogs.fail(t('ui.secret.stored_apart', { name }))
}

const store = (ws: Workspace, doc: OpenDocument, name: string, value: string) =>
  ws.attempt(ws.inTurn(() => ws.api.variableSave({ doc: doc.id, target: null, name, value, secret: true, field: null }).then(() => true)))

/**
 * Lire ce nom rendrait-il bien sa valeur ? D'après une liste relue à l'instant : un niveau plus fort qui le remplace
 * rendrait la sienne. `null` : refusé, et c'est dit. Sinon, vrai si le coffre de ce poste peut en avoir une.
 */
async function mayReveal(ws: Workspace, doc: OpenDocument, name: string): Promise<boolean | null> {
  const variables = await ws.attempt(freshVariables(ws, doc))
  if (!variables) return null
  const listed = variables.get(name)
  if (listed && (['global', 'session'].includes(listed.origin.level) || listed.origin.path !== null)) {
    ws.dialogs.fail(t('ui.variables.out_of_reach', { name, place: targetName(ws, listed.origin) }))
    return null
  }
  return !listed?.missing || secretsHeldBack(ws, doc) !== null
}

/** La valeur reste aussi au coffre : fermer sans enregistrer ne doit pas la perdre. */
export async function makePlain(ws: Workspace, doc: OpenDocument, variable: FileVariable) {
  const name = String(variable.name ?? '')
  const replace = replacer(ws, doc, variable)
  const mayHaveValue = await mayReveal(ws, doc, name)
  if (mayHaveValue === null) return
  if (!mayHaveValue) return replace(asPlain(variable, ''))
  const choice = await ws.dialogs.ask({
    title: t('ui.variables.to_file_title', { name }),
    text: t('ui.variables.to_file_text'),
    choices: [cancelChoice(), { id: 'write', label: t('ui.variables.to_file'), style: 'strong' }],
    initial: 'cancel',
    warning: 'alert',
  })
  // Pendant la question, un autre niveau a pu prendre ce nom.
  if (choice !== 'write' || (await mayReveal(ws, doc, name)) === null) return
  const value = await ws.attempt(ws.api.secretReveal({ doc: doc.id, name }))
  if (value !== null && !replace(asPlain(variable, value))) ws.say('ui.variables.gone', { name })
}

/** Valeur secrète écrite en clair dans le fichier : elle passe au coffre, et la déclaration reste seule. */
export async function storeClearValue(ws: Workspace, doc: OpenDocument, variable: FileVariable, mask: string) {
  const name = String(variable.name ?? '')
  if (secretsNamed(own(doc), name).length > 1) return ws.dialogs.fail(t('ui.variables.secret_twice', { name }))
  const replace = replacer(ws, doc, variable)
  const value = await ws.attempt(ws.api.secretReveal({ doc: doc.id, name: mask }))
  if (value === null || !(await store(ws, doc, name, value))) return
  if (replace(asSecret(variable))) ws.say('ui.secret.stored', { name })
  else ws.dialogs.fail(t('ui.secret.stored_apart', { name }))
}
