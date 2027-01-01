// Gestes du volet requête : fichiers joints, jeton OAuth 2.0, proxy de la collection, certificat du serveur.

import { tick } from 'svelte'
import type { RelPath, Write } from '../api'
import { failureOf } from '../api/failure'
import { environmentLook } from '../color'
import { failureText, type Key, t } from '../i18n.svelte'
import { authFieldId, type Part, placeOf } from '../places'
import { authKind, type Context } from './contexts.svelte'
import { cancelChoice } from './dialogs.svelte'
import type { OpenDocument } from './documents.svelte'
import type { Workspace } from './workspace.svelte'

// ---- Accords : la question est posée par le système, au nom de Rust

/** `null` : un échec, déjà dit. Faux : l'utilisateur a refusé, et rien d'autre ne change. */
async function agree(ws: Workspace, doc: OpenDocument, command: 'filesAllow' | 'proxyAllow', refused: Key): Promise<boolean> {
  const isAgreed = await ws.attempt(ws.documents.flush(doc.id).then(() => ws.api[command]({ doc: doc.id, revision: doc.confided })))
  if (isAgreed === false) ws.say(refused)
  if (isAgreed) await ws.contexts.refresh(doc)
  return isAgreed === true
}
export const allowFile = (ws: Workspace, doc: OpenDocument) => agree(ws, doc, 'filesAllow', 'ui.files.refused')
export const allowProxy = (ws: Workspace, doc: OpenDocument) => agree(ws, doc, 'proxyAllow', 'ui.proxy.refused')

/** Chemins choisis, à écrire tels quels. Vide : l'utilisateur a renoncé, ou un échec déjà dit. */
export const saidGone = (ws: Workspace) => ws.dialogs.fail(t('ui.files.gone'))
export const pickFiles = async (ws: Workspace, doc: OpenDocument, many: boolean, certificate = false) => (await ws.attempt(ws.api.filesPick({ doc: doc.id, many, certificate }))) ?? []

// ---- Certificat

/** Pour le serveur que montre l'aperçu, qui le dit ensuite (`Preview.verifyTls`). */
export async function verifyTls(ws: Workspace, doc: OpenDocument, verify: boolean) {
  const isSet = await ws.attempt(ws.documents.flush(doc.id).then(() => ws.api.docVerifyTls({ doc: doc.id, revision: doc.confided, verify })).then(() => true))
  if (isSet) await ws.contexts.refresh(doc)
}

// ---- Environnement protégé

/**
 * Rend ce que l'utilisateur a accepté d'écrire, tel que la question le citait, et le contenu qu'elle concernait. `pick` : ce que
 * Rust dit que ce geste écrirait ; rien, et aucune question n'est posée. `null` : il renonce.
 */
export async function mayWrite(ws: Workspace, doc: OpenDocument, pick: (context: Context) => Array<Write> | undefined, label: string, answers: Array<[string, string]> = []) {
  const environment = ws.environmentOf(doc)
  if (!environment?.protected) return { writes: [], content: '' }
  await ws.contexts.preview(doc)
  // Un jeton expire sans que rien ne l'annonce.
  if (authKind(doc, ws.contexts.of(doc.id).preview) === 'oauth2') await ws.contexts.refresh(doc)
  let context = ws.contexts.of(doc.id)
  if (answers.length) {
    const preview = await ws.attempt(ws.api.requestPreview({ doc: doc.id, revision: doc.confided, environment: environment.path, answers }))
    if (!preview) return null
    context = { ...context, preview }
  }
  const accepted = { writes: pick(context) ?? [], content: JSON.stringify(doc.content) }
  if (!accepted.writes.length) return accepted
  const isRequest = ({ method, address }: Write) => method === context.preview?.method && address === context.preview.address
  const { icon } = environmentLook(environment, ws.scheme)
  const choice = await ws.dialogs.ask({
    title: icon === 'production' ? t('ui.protected.title_production') : t('ui.protected.title', { environment: environment.name }),
    subject: accepted.writes.map(({ method, address }) => `${method} ${address}`).join('\n'),
    text: t(accepted.writes.some(isRequest) ? 'ui.protected.text' : 'ui.protected.token_text', { name: doc.name }),
    choices: [cancelChoice(), { id: 'send', label, style: 'strong', keys: ['Tab', 'Enter'] }],
    // Ctrl+Entrée ouvre la question : la même touche ne doit pas y répondre.
    initial: 'cancel',
    warning: icon,
  })
  return choice === 'send' ? accepted : null
}

// ---- Jeton

/** Version du document et environnement : un échec ne vaut plus dès que l'un des deux change. */
export const tokenSubject = (ws: Workspace, doc: OpenDocument) => `${doc.revision} ${ws.environmentOf(doc)?.path ?? ''}`

/** `null` : l'utilisateur a renoncé, rien n'a été demandé. */
export async function obtainToken(ws: Workspace, doc: OpenDocument): Promise<boolean | null> {
  const lost = ws.tokens.of(doc.id).asking ? null : await ws.settle(doc.id)
  if (!lost) return false
  const accepted = await mayWrite(ws, doc, ({ token }) => token?.writes, t('ui.advice.token'))
  if (!accepted) return null
  const send = ws.tokens.begin(doc.id)
  const isOpen = () => ws.documents.get(doc.id) !== null
  try {
    await ws.documents.flushAll()
    await ws.api.tokenFetch({ doc: doc.id, revision: doc.confided, environment: ws.environmentOf(doc)?.path ?? null, send, confirmed: accepted.writes })
    await ws.contexts.refresh(doc)
    ws.tokens.end(doc.id)
    ws.dialogs.say(t('ui.token.obtained'), lost)
    return true
  } catch (reason) {
    if (!isOpen()) return false
    const failure = failureOf(reason)
    const isCancelled = failure.code === 'ui.cancelled'
    ws.tokens.end(doc.id, isCancelled ? null : failure, tokenSubject(ws, doc))
    if (isCancelled) ws.dialogs.say(t('ui.token.cancelled'), lost)
    else ws.dialogs.announce(failureText(failure))
    await ws.contexts.refresh(doc)
    return false
  }
}

/** Demande un jeton ; refusé à cause d'un champ, y mène : plus bas que l'écran, l'erreur passerait inaperçue. */
export async function askToken(ws: Workspace, doc: OpenDocument) {
  if ((await obtainToken(ws, doc)) !== false) return
  const { failure } = ws.tokens.of(doc.id)
  if (!failure || ws.doc !== doc) return
  ws.requestTab = 'auth'
  await tick()
  const base = `${placeOf(doc.kind, 'auth')}/`
  if (failure.field?.startsWith(base)) document.getElementById(authFieldId(failure.field.slice(base.length)))?.focus()
}

export async function cancelToken(ws: Workspace, doc: OpenDocument) {
  const { asking } = ws.tokens.of(doc.id)
  if (asking) await ws.attempt(ws.api.sendCancel({ send: asking.id }))
}

export async function forgetToken(ws: Workspace, doc: OpenDocument) {
  if ((await ws.attempt(ws.api.tokenForget({ doc: doc.id }).then(() => true))) === null) return
  ws.say('ui.token.forgotten')
  await ws.contexts.refresh(doc)
}

// ---- Authentification transmise

/** Dossier ou collection que désigne un fichier cité par une erreur : `Clients/folder.yml`, `opencollection.yml`. */
export const parentOfFile = (file: string): RelPath => file.replace(/(^|\/)(folder|opencollection)\.yml$/, '')

/** Ouvre le dossier ou la collection qui transmet l'authentification, sur ce volet. */
export const openAuth = (ws: Workspace, doc: OpenDocument, path: RelPath) => openOn(ws, doc, path, 'auth')
/** Réglages de sa collection, proxy compris. */
export const openCollectionSettings = (ws: Workspace, doc: OpenDocument) => openOn(ws, doc, '', 'settings')
async function openOn(ws: Workspace, doc: OpenDocument, path: RelPath, part: Part) {
  if (doc.collection && (await ws.open(doc.collection, path, false))) ws.requestTab = part
}
