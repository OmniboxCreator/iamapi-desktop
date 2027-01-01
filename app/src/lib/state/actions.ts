// Gestes de l'utilisateur, appelés par les boutons, les menus et les raccourcis.

import type { DocId, FileVariable, Missing, Origin, RelPath, Variable, VariableTarget } from '../api'
import { failureOf } from '../api/failure'
import { remarks } from '../exchange'
import { focusAddress } from '../focus'
import { failureText, t } from '../i18n.svelte'
import { placeOf, readAt, writeAt } from '../places'
import { asSecret, employedAt, withText } from '../variables'
import { mayWrite, tokenSubject } from './compose'
import { authKind } from './contexts.svelte'
import { requestFile, type Workspace } from './workspace.svelte'
import type { OpenDocument } from './documents.svelte'
import type { Stored } from './held.svelte'
import { launch, leaveEntry } from './series.svelte'
import type { Recent } from './sends.svelte'

// ---- Envoyer

export type SendOptions = { insecure?: boolean; allowMissing?: boolean }

/** `doc` : à donner après une attente, car l'onglet affiché a pu changer. */
export async function send(ws: Workspace, { insecure = false, allowMissing = false }: SendOptions = {}, given?: OpenDocument) {
  // Juste après un changement d'onglet, le document se lit encore.
  const doc = given ?? (await ws.loadActive())
  if (doc && (doc.kind === 'folder' || doc.kind === 'collection')) return launch(ws, doc)
  if (doc && doc.kind !== 'request') return ws.say('ui.send.not_request')
  const lost = doc && !ws.sends.of(doc.id).current ? await ws.settle(doc.id) : null
  if (!doc || !lost) return
  if (doc.content.type !== 'value' || doc.misshapen) return ws.dialogs.say(t('ui.send.as_text'), lost)
  if (!String(requestFile(doc).http?.url ?? '').trim()) {
    ws.dialogs.say(t('ui.send.no_address'), lost)
    return focusAddress()
  }
  const environment = ws.environmentOf(doc)
  const scripts = ws.playsScripts(doc)
  // En production, la confirmation doit citer l’adresse déjà complétée.
  if (environment?.protected) await ws.contexts.preview(doc)
  const answers = environment?.protected ? await askValues(ws, doc) : []
  if (!answers) return
  const accepted = await mayWrite(ws, doc, ({ preview }) => preview?.writes, sendLabel(ws), answers)
  if (!accepted) return
  // La réponse remplace l'échec précédent, mais l'explication d'un échec reste lisible pendant l'attente.
  const result = await ws.sends.run(doc, environment, async (id, hand) => {
    await ws.documents.flushAll()
    await ws.contexts.preview(doc)
    // Fichier relu pendant la question : elle ne portait pas sur ce qui partirait.
    if (accepted.writes.length && accepted.content !== JSON.stringify(doc.content)) throw STALE
    const values = environment?.protected ? answers : await askValues(ws, doc)
    if (!values) throw { code: 'ui.cancelled', params: {}, field: null }
    hand(ws.contexts.of(doc.id).preview?.address ?? '')
    return ws.api.requestSend({
      doc: doc.id,
      revision: doc.confided,
      environment: environment?.path ?? null,
      send: id,
      confirmed: accepted.writes,
      insecure,
      allowMissing,
      scripts,
      answers: values,
    })
  })
  announce(ws, doc, result)
  // Il a pu demander un jeton.
  if (authKind(doc, ws.contexts.of(doc.id).preview) === 'oauth2') void ws.contexts.refresh(doc)
}
const STALE = { code: 'ui.doc_stale', params: {}, field: null }

async function askValues(ws: Workspace, doc: OpenDocument) {
  const missing = ws.contexts.of(doc.id).preview?.missing ?? []
  const answers: Array<[string, string]> = []
  const content = missing.length ? JSON.stringify(doc.content) : null
  for (const { name, secret } of missing) {
    if (secret || !name.startsWith('?') || !name.slice(1).trim()) continue
    const value = await ws.dialogs.askValue(name)
    if (value === null) return null
    answers.push([name, value])
  }
  if (answers.length && content !== JSON.stringify(doc.content)) {
    ws.say('ui.doc_stale')
    return null
  }
  return answers
}

function announce(ws: Workspace, doc: OpenDocument, result: 'done' | 'failed' | 'cancelled' | 'busy') {
  const { last, broken } = ws.sends.of(doc.id)
  if (result === 'done' && last) ws.dialogs.announce([t('ui.send.announce', { status: `${last.status} ${last.reason}`, ms: last.timings.total }), ...remarks(last)].join('. '))
  if (result === 'cancelled') ws.dialogs.announce(t('ui.send.cancelled'))
  if (result !== 'failed' || !broken) return
  ws.dialogs.announce(failureText(broken.failure))
  // Se lit aussi au champ en cause, dans le volet Authentification.
  if (broken.failure.code.startsWith('oauth.')) ws.tokens.refuse(doc.id, broken.failure, tokenSubject(ws, doc))
}

/** Le bouton dit où part la requête dès que l'environnement est protégé. */
export function sendLabel(ws: Workspace): string {
  if (!ws.environment?.protected) return t('ui.action.send')
  return ws.look.icon === 'production' ? t('ui.send.to_production') : t('ui.send.to', { environment: ws.environmentName })
}

/** Le détail d'une requête de la série se referme d'abord : un second appui arrête la série. */
export async function cancelSend(ws: Workspace) {
  if (!ws.doc) return
  const { run } = ws.series.of(ws.doc.id)
  if (run?.viewed && ws.requestTab === 'run') await leaveEntry(run)
  else await ws.cancel(ws.doc.id)
}

// ---- Environnement et variables

export async function selectEnvironment(ws: Workspace, environment: RelPath | null) {
  const { collection } = ws
  if (!collection || collection.environment === environment) return
  // Un envoi juste après doit viser l'environnement que montre l'écran : il ne change qu'une fois Rust prévenu.
  await ws.documents.flushAll().catch(() => {})
  const before = ws.environment
  if ((await ws.attempt(ws.api.environmentSelect({ collection: collection.id, environment }).then(() => true))) === null) return
  ws.contexts.invalidate()
  if (!before?.protected) ws.previousEnvironment.set(collection.id, before?.path ?? null)
  ws.collections = ws.collections.map((other) => (other.id === collection.id ? { ...other, environment } : other))
  if (ws.doc) ws.sends.forgetFailure(ws.doc.id)
  ws.dialogs.announce(t('ui.environment.announce', { name: ws.environmentName }))
  await ws.refreshContext()
}

type Declared = {
  name: string
  value: string
  secret: boolean
  /** Sa ligne existe déjà, secrète, peut-être décochée : aucune autre ne change, aucune ne naît. */
  isDeclared?: boolean
}

/** Range une valeur. Rejette sans rien oublier : l'appelant garde la saisie à l'écran. */
export async function saveVariable(ws: Workspace, doc: OpenDocument, { target: asked, field, ...args }: Declared & { target: VariableTarget; field: string | null }) {
  await ws.documents.flushAll()
  // Le document affiché se désigne par `null` : son fichier attend peut-être un brouillon, où va la déclaration.
  const target = asked === doc.path ? null : asked
  // Ouvert en texte, sa déclaration ne s'écrirait nulle part : au coffre, la valeur ne servirait à rien.
  if (target === null && doc.content.type !== 'value') throw { code: 'ui.variables.as_text', params: {}, field: null }
  const { name, value, secret } = args
  if (target !== null || secret) await ws.api.variableSave({ doc: doc.id, target, name, value, secret, field })
  if (target === null) {
    ws.documents.editValue(doc, (file) => declare(file, placeOf(doc.kind, 'variables'), args))
    await ws.documents.flush(doc.id)
  }
  await ws.contexts.refresh(doc)
}

/** Une seule ligne change, celle qui sert : une autre du même nom, décochée, garde souvent une valeur à reprendre. */
function declare<File extends object>(file: File, place: string, { name, value, secret, isDeclared = false }: Declared): File {
  const variables = (readAt(file, place) ?? []) as Array<FileVariable>
  const at = employedAt(variables, name)
  if (isDeclared && !variables[at]?.secret) return file
  const filled = (variable: FileVariable) => (secret ? asSecret(variable) : withText(variable, value))
  return writeAt(file, place, at < 0 ? [...variables, filled({ name })] : variables.with(at, filled(variables[at]!)))
}

/** Où remplir une variable : là où elle est déclarée, sinon l'environnement actif, la collection, le document. */
export function targetFor(ws: Workspace, doc: OpenDocument, missing: Missing | null): VariableTarget {
  if (missing?.origin) return missing.origin.path
  const target = ws.environmentOf(doc)?.path ?? (ws.collectionOf(doc) ? '' : null)
  return target === doc.path ? null : target
}

export function targetName(ws: Workspace, target: VariableTarget | Origin): string {
  if (target && typeof target === 'object') {
    if (target.level === 'global' || target.level === 'session') return t(`ui.origin.${target.level}`)
    target = target.path
  }
  if (target === null) return t(`ui.this.${ws.doc?.kind ?? 'request'}`)
  if (target === '') return t('ui.origin.collection', { name: ws.collection?.name ?? '' })
  const environment = ws.collection?.environments.find((other) => other.path === target)
  if (environment) return t('ui.origin.environment', { name: environment.name })
  const folder = ws.trees.get(ws.collection?.id ?? '')?.find((node) => node.path === target)
  return t('ui.origin.folder', { name: folder?.name ?? target })
}

/** « environnement Recette », d'après la portée `environment/Recette` d'un secret dans le coffre. */
export function scopeName(scope: string, collection: string): string {
  const [, kind = scope, name = ''] = scope.match(/^(\w+)\/(.*)$/) ?? []
  if (kind === 'environment') return t('ui.origin.environment', { name })
  return kind === 'folder' ? t('ui.origin.folder', { name }) : kind === 'collection' ? t('ui.origin.collection', { name: collection }) : name.replace(/\.yml$/, '')
}

/** Pourquoi un secret déclaré n'a pas de valeur ici, alors que rien ne manque peut-être. `null` : il en manque bien une. */
export function secretsHeldBack(ws: Workspace, doc: OpenDocument): string | null {
  const { vault } = ws
  // Un poste qui n'a encore aucun coffre n'a rien gardé : le secret est bien sans valeur.
  const isAbsent = vault.type === 'unavailable' && vault.canCreate
  if (vault.type !== 'ready' && !isAbsent) return t(`ui.vault.${vault.type}`)
  return ws.collectionOf(doc)?.state.type === 'copied' ? t('ui.identity.pending') : null
}

/**
 * Variables relues à l'instant. Rejette si elles sont illisibles : une table absente, ou d'avant, ne dit ni qu'un nom est
 * libre, ni qu'une variable est sans valeur, ni à qui est le secret que l'on va lire.
 */
export async function freshVariables(ws: Workspace, doc: OpenDocument): Promise<ReadonlyMap<string, Variable>> {
  await ws.documents.flushAll()
  return new Map((await ws.api.variablesList({ doc: doc.id })).map((variable) => [variable.name, variable]))
}

type Secret = { name: string; value: string; field: string; place: (reference: string) => boolean; again?: Stored | null }
/**
 * Met la valeur d'un champ secret au coffre, sous un nom libre : remplacer celle d'un autre champ passerait inaperçu. `again` : la
 * variable déjà créée pour le début de cette valeur, à remplacer, elle.
 * `place` écrit la référence dans le champ, et rend faux si, depuis, il a disparu ou désigne autre chose.
 */
export function storeSecret(ws: Workspace, doc: OpenDocument, { name, value, field, place, again }: Secret): Promise<Stored> {
  return ws.inTurn(async () => {
    const taken = new Set((await freshVariables(ws, doc)).keys())
    const target = targetFor(ws, doc, null)
    const free = () => {
      let chosen = name
      for (let i = 2; taken.has(chosen); i++) chosen = `${name}_${i}`
      return chosen
    }
    const save = async (chosen: string): Promise<string> => {
      try {
        await saveVariable(ws, doc, { target, name: chosen, value, secret: true, field })
        return chosen
      } catch (reason) {
        // Celui d'une ligne décochée : ce n'est pas une variable, mais le coffre garde sa valeur.
        if (failureOf(reason).code !== 'ui.name_taken') throw reason
        taken.add(chosen)
        return save(free())
      }
    }
    const chosen = await save(again?.target === target ? again.name : free())
    if (place(`{{${chosen}}}`)) ws.say('ui.secret.stored', { name: chosen })
    else ws.dialogs.fail(t('ui.secret.stored_apart', { name: chosen }))
    return { target, name: chosen }
  })
}

// ---- Documents

export async function newRequest(ws: Workspace) {
  const doc = await ws.attempt(ws.api.docNew({ collection: ws.collection?.id ?? null }))
  if (!doc) return
  await ws.show(ws.documents.receive(doc))
  focusAddress()
}

/** Le fichier tel qu'il est écrit, secrets en clair compris : geste explicite. Un formulaire y revient quand il se lit. */
export async function openText(ws: Workspace, doc: OpenDocument) {
  await ws.documents.flush(doc.id).catch(() => {})
  const received = await ws.attempt(ws.api.docAsText({ doc: doc.id }))
  if (received) ws.documents.receive(received)
  return received
}

/** Une valeur encore dans son champ s'enregistre aussi : le document ne la compte pas comme une modification. */
export async function saveActive(ws: Workspace) {
  const { doc } = ws
  const isWaiting = [...ws.unstored].some((held) => held.slot.doc === doc?.id)
  if (doc && (doc.isModified || doc.path === null || isWaiting)) await ws.save(doc)
}

/** Envoi passé rouvert depuis « Derniers envois ». */
export async function reopen(ws: Workspace, { doc, collection, path, exchange }: Recent) {
  // Ouverture ratée, ou autre onglet choisi depuis : cette réponse n'est pas celle du document affiché.
  const opened = ws.tabs.has(doc) ? await ws.activate(doc) : collection !== null && path !== null ? await ws.open(collection, path, false) : null
  if (!opened) return
  ws.sends.view(opened.id, exchange)
  void ws.attempt(ws.api.responseReopen({ response: exchange.response, doc: opened.id }))
}

export function clearResponse(ws: Workspace, doc: DocId) {
  const response = ws.sends.clear(doc)
  if (response) void ws.attempt(ws.api.responseClear({ response }))
  ws.say('ui.response.cleared')
}

export async function clearRecent(ws: Workspace) {
  for (const response of ws.sends.clearRecent()) void ws.attempt(ws.api.responseClear({ response }))
  ws.say('ui.recent.cleared')
}

/** `isWhole` : faux si une option n'est pas reprise. L'utilisateur le lit, et décide lui-même d'envoyer. */
export async function openCurl(ws: Workspace, text: string): Promise<{ doc: OpenDocument; isWhole: boolean } | null> {
  const imported = await ws.attempt(ws.api.curlOpen({ text, collection: ws.collection?.id ?? null }))
  if (!imported) return null
  const doc = ws.documents.receive(imported.doc)
  const leftOut = imported.lines.flatMap((line) => line.reasons).map(failureText)
  if (leftOut.length) ws.leftOut.set(doc.id, leftOut)
  await ws.show(doc)
  if (leftOut.length) ws.dialogs.announce(`${t('ui.curl.left_out')} ${leftOut.join(' ')}`)
  return { doc, isWhole: !leftOut.length }
}

// ---- Fenêtre

export function toggleLayout(ws: Workspace, position = ws.layout.position === 'right' ? ('bottom' as const) : ('right' as const)) {
  ws.layout.position = position
  ws.layout.changed()
}

export const ZOOM = { min: 80, max: 200, step: 10 }
export async function zoom(ws: Workspace, step: -1 | 0 | 1) {
  const wanted = step === 0 ? 100 : ws.settings.zoom + step * ZOOM.step
  const value = Math.min(ZOOM.max, Math.max(ZOOM.min, wanted))
  // Au bout de sa course, le bouton reste là, et n'écrit rien.
  if (step !== 0 && value === ws.settings.zoom) return
  await ws.saveSettings({ zoom: value })
  ws.say('ui.zoom.value', { value: ws.settings.zoom })
}

export async function copy(ws: Workspace, text: string, message: string, sensitive = false) {
  if ((await ws.attempt(ws.api.clipboardWrite({ text, sensitive }).then(() => true))) !== null) ws.dialogs.say(message)
}
