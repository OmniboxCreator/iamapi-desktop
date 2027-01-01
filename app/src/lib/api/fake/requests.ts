// Variables, aperçu, envoi et lecture des réponses.

import type { Commands, EnvironmentFile, FileVariable, ParentFile } from '../index'
import { placeOf, readAt } from '../../places'
import { MASK } from '../../template'
import { asSecret, employedAt, secretsNamed, withText } from '../../variables'
import type { AllowedServer, DocId, Exchange, Failure, Header, Phase, SendId, Write } from '../types'
import { type Core, unavailable } from './core'
import { type FakeCollection, type Item, secretKey } from './data'
import { nameOf } from './documents'
import type { Open } from './documents'
import { isSensitive } from './issues'
import { chainOf, scopesOf } from './lineage'
import { refuseUnconfirmed, tokenCommands } from './oauth'
import { PASSPHRASE } from './organise'
import { bodyText, collectionProxy, type Facts, inheritedSettings, isThisMachine, preview, serverOf } from './preview'
import { type Answer, answer, View } from './server'
import { jsonFault } from './json'
import { failure, indentJson } from './text'

const PHASES: Array<Phase> = ['dns', 'connect', 'tls', 'send', 'wait', 'download']
export const SAFE = ['GET', 'HEAD', 'OPTIONS']
export const HAS_HOST = /^https?:\/\/[^/]/
export const NO_HOST = failure('request.url_host', {}, '/http/url')
const sleep = (ms: number) => new Promise<void>((done) => setTimeout(done, ms))

export const writeClipboard = async (text: string) => navigator.clipboard.writeText(text).catch(() => Promise.reject(failure('ui.clipboard')))

// ---- Variables et secrets

function reveal(core: Core, { doc, name }: { doc: DocId; name: string }): string {
  const open = core.world.document(doc)
  const pointer = name.match(/^\$masked:(.*)$/)?.[1]
  if (pointer) return String(readAt(open.source, pointer) ?? '')
  core.world.needVault(open.collection)
  const origin = scopesOf(core.world, open).list().find((variable) => variable.name === name)?.origin
  const value = core.world.secret(open.collection, origin?.path ?? core.world.ownKey(open), name)
  if (value === undefined) throw failure('request.missing_variables', { names: name })
  return value
}

const linesOf = (collection: FakeCollection, holder: Item): Array<FileVariable> =>
  (collection.environments.includes(holder) ? (holder.value as EnvironmentFile).variables : (holder.value as ParentFile).request?.variables) ?? []

/** Écrit la déclaration dans le fichier d'un environnement, d'un dossier ou de la collection. `value` : `null` si elle est secrète. */
function declare(collection: FakeCollection, holder: Item, name: string, value: string | null) {
  const isEnvironment = collection.environments.includes(holder)
  const file = holder.value as EnvironmentFile & ParentFile
  const list = linesOf(collection, holder)
  // Comme Rust : seul le texte change, son type et ses autres variantes restent.
  const next = (variable: FileVariable) => (value === null ? asSecret(variable) : withText(variable, value))
  const at = employedAt(list, name)
  const variables = at < 0 ? [...list, next({ name })] : list.with(at, next(list[at]!))
  holder.isBare = false
  holder.value = isEnvironment ? { ...file, variables } : { ...file, request: { ...file.request, variables } }
}

function holds(core: Core, collection: string, environment: Item, name: string): boolean {
  const { variables = [] } = environment.value as EnvironmentFile
  const declared = variables[employedAt(variables, name)]
  return declared?.secret ? core.world.secrets.has(secretKey(collection, environment.segment, name)) : Boolean(declared?.value)
}

export const variableCommands = (core: Core) =>
  ({
    variablesList: async ({ doc }) => scopesOf(core.world, core.world.document(doc)).list(),
    async variableSave({ doc, target, name, value, secret: isAsked, field }) {
      const open = core.world.document(doc)
      // Rust impose le coffre, quoi que demande l'écran : nom déjà secret à un niveau ou un autre, champ sensible.
      const isKnownSecret = () => scopesOf(core.world, open).scopes.some(({ variables }) => variables.some((variable) => variable.secret && variable.name === name))
      const secret = isAsked || (field !== null && isSensitive(open.kind, core.world.current(open.item, open), field)) || isKnownSecret()
      const holder = target === null || !open.collection ? null : core.world.find(open.collection, target)
      const shown = [...core.world.open.values()].find((other) => holder && other.item === holder)
      if (shown?.draft) throw failure('ui.doc_draft_open')
      // Le coffre n'a qu'une valeur par nom : celle d'une ligne décochée ne se remplace que depuis cette ligne.
      const lines = holder ? linesOf(open.collection!, holder) : ((readAt(core.world.current(open.item, open), placeOf(open.kind, 'variables')) ?? []) as Array<FileVariable>)
      const isTaken = employedAt(lines, name) < 0 && secretsNamed(lines, name).length > 0
      if (secret && isTaken && (holder || field !== null)) throw failure('ui.name_taken', { name })
      if (secret) {
        core.world.needVault(open.collection)
        const place = (target === null && open.draft && open.lines?.place(name)) || name
        core.world.secrets.set(secretKey(open.collection?.id ?? '', target ?? core.world.ownKey(open), place), value)
      }
      if (!holder || !open.collection) return
      declare(open.collection, holder, name, secret ? null : value)
      if (shown) core.world.emit({ type: 'docChanged', doc: core.world.toDoc(shown) })
      core.world.emit({ type: 'variablesChanged', collection: open.collection.id })
    },
    secretReveal: async (args) => reveal(core, args),
    secretCopy: async (args) => writeClipboard(reveal(core, args)),
    async secretForget({ doc, target, name }) {
      const open = core.world.document(doc)
      core.world.needVault(open.collection)
      const place = (target === null && open.draft && open.lines?.sourceOf(name)) || name
      core.world.secrets.delete(secretKey(open.collection?.id ?? '', target ?? core.world.ownKey(open), place))
      core.world.emit({ type: 'variablesChanged', collection: open.collection?.id ?? '' })
    },
    async vaultUnlock({ passphrase }) {
      const { vault } = core.world
      if (vault.type === 'locked' && passphrase !== PASSPHRASE) throw failure('secrets.passphrase_wrong')
      // Aucune phrase à donner : le trousseau est interrogé de nouveau.
      if (vault.type === 'unavailable' && !vault.canCreate) return core.world.needVault(null)
      // Coffre neuf : ce poste n'a encore aucun secret.
      if (vault.type === 'unavailable') core.world.secrets.clear()
      core.world.openVault()
    },
    ...tokenCommands(core),
  }) satisfies Partial<Commands>

const ownerOf = ({ collection, id }: Open) => collection?.id ?? id
/** Ce que la résolution doit savoir hors des fichiers de la collection. */
export const factsOf = ({ world, options, settings }: Core, open: Open): Facts => ({
  sizeOf: (path, field) => world.disk.size(open.collection?.root ?? '', ownerOf(open), path, options.has('vague') ? null : field),
  isAllowed: (proxy) => open.collection?.proxies.has(proxy) ?? false,
  isByScript: settings.proxy.mode === 'script',
})
const resolved = (core: Core, open: Open, answers: Array<[string, string]> = []) => {
  const scopes = scopesOf(core.world, open)
  scopes.answers = new Map(answers)
  return preview(chainOf(core.world, open), scopes, factsOf(core, open))
}

/** Ce que cet envoi écrirait, dans l'ordre. */
const writesOf = (core: Core, open: Open, { method, address }: ReturnType<typeof preview>): Array<Write> => [...core.tokens.needed(open), ...(SAFE.includes(method) ? [] : [{ method, address }])]

export const previewCommands = (core: Core) =>
  ({
    async bodyFormat({ text, kind }) {
      if (kind === 'xml') return unavailable()
      const fault = jsonFault(text)
      if (fault) throw fault
      return indentJson(text)
    },
    async requestPreview({ doc, revision, environment, answers }) {
      const open = core.world.document(doc)
      core.world.check(open, revision)
      if ((open.collection?.environment ?? null) !== environment) throw failure('ui.environment_changed')
      const result = resolved(core, open, answers)
      if (result.address && !result.missing.length && !HAS_HOST.test(result.address)) throw NO_HOST
      const elsewhere = (name: string) => (open.collection?.environments ?? []).filter((env) => env.segment !== environment && holds(core, open.collection!.id, env, name)).map(nameOf)
      const verifyTls = !open.unchecked.has(serverOf(result.address) ?? '')
      return { ...result, writes: writesOf(core, open, result), verifyTls, missing: result.missing.map((missing) => ({ ...missing, elsewhere: elsewhere(missing.name) })) }
    },
    async docVerifyTls({ doc, revision, verify }) {
      const open = core.world.document(doc)
      core.world.check(open, revision)
      const server = serverOf(resolved(core, open).address)
      if (!server) throw NO_HOST
      if (verify) open.unchecked.delete(server)
      else open.unchecked.add(server)
    },
    async settingsInherited({ doc }) {
      const open = core.world.document(doc)
      const { parents } = chainOf(core.world, open)
      return inheritedSettings(open.kind === 'request' ? parents : parents.slice(1), core.settings)
    },
    /** `pick=<chemin>|<chemin>` : ce que l'utilisateur choisirait dans le dialogue. Vide : il renonce. */
    async filesPick({ doc, many }) {
      const open = core.world.document(doc)
      const root = open.collection?.root ?? ''
      const chosen = (core.options.get('pick') ?? '/home/moi/projets/boutique/pieces/photo façade.jpg|/home/moi/Images/enseigne.png').split('|').filter(Boolean)
      return chosen.slice(0, many ? undefined : 1).map((path) => {
        const shown = core.world.disk.shown(root, path)
        allowing(core, open, () => core.world.disk.size(root, ownerOf(open), shown, ''))
        return shown
      })
    },
    async filesAllow({ doc, revision }) {
      const open = core.world.document(doc)
      core.world.check(open, revision)
      if (core.options.get('refuse')) return false
      return allowing(core, open, () => resolved(core, open))
    },
    async scriptsAllow({ collection, modules }) {
      if (core.options.get('refuse')) return false
      core.world.scripts.set(collection, modules ? 'modules' : 'on')
      core.world.emit({ type: 'collectionChanged', collection: core.world.describe(core.world.collection(collection)) })
      return true
    },
    async scriptsForget({ collection, modules }) {
      if (modules) core.world.scripts.set(collection, 'on')
      else core.world.scripts.delete(collection)
      if (!modules) core.world.session.delete(collection)
      core.world.emit({ type: 'collectionChanged', collection: core.world.describe(core.world.collection(collection)) })
      core.world.emit({ type: 'variablesChanged', collection })
    },
    async secretServers({ collection }) {
      core.world.needVault(core.world.collection(collection))
      return serversOf(core, collection)
    },
    async serverRevoke({ collection, rank, shown }) {
      const row = serversOf(core, collection)[rank]
      if (JSON.stringify(row) !== JSON.stringify(shown)) throw failure('ui.doc_stale')
      const { scope, name, server } = shown
      if (scope === 'proxy') core.world.collection(collection).proxies.delete(server)
      else if (scope === 'unchecked') uncheckedIn(core, collection, name).forEach((open) => open.unchecked.delete(server))
      else core.world.servers.set(collection, keptOf(core, collection).filter((one) => JSON.stringify(one) !== JSON.stringify(shown)))
      core.world.emit({ type: 'variablesChanged', collection })
    },
    async filesForget({ collection, file }) {
      core.world.disk.forget(collection, file)
      core.world.emit({ type: 'collectionChanged', collection: core.world.describe(core.world.collection(collection)) })
      core.world.emit({ type: 'variablesChanged', collection })
    },
    async proxyAllow({ doc, revision }) {
      const open = core.world.document(doc)
      core.world.check(open, revision)
      const proxy = collectionProxy(chainOf(core.world, open), scopesOf(core.world, open), factsOf(core, open))
      if (!proxy || core.options.get('refuse')) return false
      open.collection!.proxies.add(proxy.address)
      core.world.emit({ type: 'variablesChanged', collection: open.collection!.id })
      return true
    },
  }) satisfies Partial<Commands>

/** Autorise le fichier que `read` refuse, s'il peut l'être. Vrai si un accord a été donné. */
function allowing(core: Core, open: Open, read: () => unknown): boolean {
  try {
    read()
    return false
  } catch (reason) {
    const { code, params } = reason as Failure
    if (code !== 'request.file_outside') throw reason
    core.world.disk.allow(ownerOf(open), params.path!)
    if (open.collection) core.world.emit({ type: 'collectionChanged', collection: core.world.describe(open.collection) })
    core.world.emit({ type: 'variablesChanged', collection: open.collection?.id ?? '' })
    return true
  }
}

// ---- Envoyer

/** Certificat expiré, tel que `core::net` le dit : adresse jointe, émetteur, empreinte, date en temps universel. */
const expired = (host: string, port: string) =>
  failure('net.tls_expired', {
    host,
    port,
    address: '192.0.2.24',
    issuer: 'CN=Autorité interne Boutique',
    fingerprint: '3F:0C:6A:1E:8B:52:4D:0E:9A:47:5C:1B:E2:F7:D9:60:A1:4C:77:0B:DE:39:52:F8:61:0E:C4:9D:28:B3:75:EA',
    subject: `CN=${host}`,
    date: '2026-12-02T22:59:00Z',
  })

async function phases(core: Core, send: SendId, durations: Array<number>, address: string, insecure: boolean) {
  const [host = '', port = address.startsWith('http:') ? '80' : '443'] = address.replace(/^\w+:\/\//, '').split('/')[0]!.split(':')
  let at = 0
  for (const [i, phase] of PHASES.entries()) {
    if (phase === 'tls' && address.startsWith('http:')) continue
    core.world.emit({ type: 'sendProgress', send, phase, at })
    if (core.scenario === 'slow' && phase === 'wait') return new Promise(() => {})
    await sleep(durations[i]! / core.speed)
    if (core.scenario === 'network' && phase === 'connect') throw failure('net.refused', { host, port })
    if (core.scenario === 'certificate' && phase === 'tls' && !insecure) throw expired(host, port)
    at += durations[i]!
  }
}

const keptOf = (core: Core, collection: string) => core.world.servers.get(collection) ?? [
  { scope: 'scripts', name: '', server: 'https://connexion.boutique.example' },
  { scope: 'session', name: '', server: 'https://intranet.boutique.example' },
  { scope: 'profile', name: 'facturation', server: 'https://s3.eu-west-3.amazonaws.com' },
  { scope: 'collection', name: 'jeton', server: 'https://api.boutique.example' },
]
/** Documents ouverts de ce fichier : le faux cœur ne garde ce choix qu'avec eux. */
const uncheckedIn = (core: Core, collection: string, path: string | null = null) =>
  [...core.world.open.values()].filter((open) => open.collection?.id === collection && open.unchecked.size && (path === null || core.world.pathOf(open) === path))
const serversOf = (core: Core, collection: string): Array<AllowedServer> => [
  ...[...core.world.collection(collection).proxies].map((server) => ({ scope: 'proxy', name: '', server })),
  ...uncheckedIn(core, collection).flatMap((open) => [...open.unchecked].map((server) => ({ scope: 'unchecked', name: core.world.pathOf(open) ?? '', server }))),
  ...keptOf(core, collection),
]

export const sendCommands = (core: Core) =>
  ({
    async requestSend({ doc, revision, environment, send, confirmed, insecure, allowMissing, scripts, answers }) {
      // Annulé avant d'être connu : les deux commandes se sont croisées.
      if (core.cancelled.delete(send)) throw failure('ui.cancelled')
      const open = core.world.document(doc)
      core.world.check(open, revision)
      const collection = open.collection && core.world.describe(open.collection)
      if (scripts !== ((collection?.scripts ?? 'off') !== 'off')) throw failure('ui.doc_stale')
      if ((collection?.environment ?? null) !== environment) throw failure('ui.environment_changed')
      const active = collection?.environments.find((env) => env.path === environment) ?? null
      const chain = chainOf(core.world, open)
      const facts = factsOf(core, open)
      if (preview(chain, scopesOf(core.world, open), facts).missing.some((variable) => variable.secret)) core.world.needVault(open.collection)
      const scopes = scopesOf(core.world, open)
      scopes.answers = new Map(answers)
      const masked = preview(chain, scopes, facts)
      refuseUnconfirmed(open, writesOf(core, open, masked), confirmed)
      if (masked.missing.length && !allowMissing) throw failure('request.missing_variables', { names: masked.missing.map((m) => m.name).join(', ') })
      if (!HAS_HOST.test(masked.address)) throw NO_HOST
      const proxy = collectionProxy(chain, scopesOf(core.world, open), facts)
      if (proxy && !proxy.allowed) throw failure('ui.proxy_unconfirmed', { proxy: collectionProxy(chain, scopes, facts, MASK)!.address })
      const given = answer(masked.method, masked.address, scopes.render(bodyText(chain.request)))
      const sentAt = Date.now()
      const isInsecure = insecure || open.unchecked.has(serverOf(masked.address) ?? '')
      const work = core.tokens.need(open, send, sentAt).then(() => phases(core, send, given.phases, masked.address, isInsecure))
      await core.cancellable(send, work)
      core.jars.receive(open.collection?.id ?? null, masked.address.replace(/^\w+:\/\//, '').split(/[/?#]/)[0]!)
      if (collection && scripts && core.options.has('checks')) {
        core.world.session.set(collection.id, [{ name: 'ticket', value: 'AQIC5w' }, { name: 'accessToken', secret: true }])
        core.world.emit({ type: 'variablesChanged', collection: collection.id })
      }
      const hasResults = scripts && core.options.has('checks')
      return answered(core, { sent: masked, given, environment: active, sentAt, isInsecure: isInsecure && core.scenario === 'certificate' }, {
        page: hasResults,
        journal: hasResults ? [
          { level: 'log', text: 'jeton demandé' },
          { level: 'warn', text: 'il expire bientôt' },
          { level: 'table', text: 'Clients\nid | nom\n1 | <img src=x>' },
        ] : [],
        checks: hasResults ? [
          { name: 'res.status', failure: null },
          { name: 'res.body.id', failure: 'AssertionError: expected 42 to equal 7\nScript du dossier\n    Clients/folder.yml:2:10\n    Clients/folder.yml:6:3\n     1 | function controler(client) {\n     2 |   expect(client.id).to.equal(7)\n     3 | }' },
        ] : [],
      })
    },
    async sendCancel({ send }) {
      const stop = core.sending.get(send)
      if (stop) stop()
      else core.cancelled.add(send)
    },
    async sendAnswer({ send, values }) {
      core.asked.get(send)?.(values)
      core.asked.delete(send)
    },
  }) satisfies Partial<Commands>

// ---- Lire une réponse

export const responseCommands = (core: Core) =>
  ({
    async responseView({ response: id, format, columns }) {
      const { body, kind } = core.response(id)
      const next = new View(core.nextId('vue'), body, kind, format, columns)
      core.views.set(next.info.id, next)
      return next.info
    },
    responseRows: async ({ view: id, from, count: wanted }) => core.view(id).rows(from, wanted),
    responseFold: async ({ view: id, row }) => core.view(id).fold(row),
    responseSearch: async ({ view: id, query, index }) => core.view(id).search(query, index),
    responseCopy: ({ view: id, range }) => writeClipboard(range ? core.view(id).slice(range.from, range.to) : core.view(id).text),
    async responseSave({ response: id }) {
      const link = document.createElement('a')
      link.href = URL.createObjectURL(new Blob([core.response(id).body]))
      link.download = 'reponse'
      link.click()
      URL.revokeObjectURL(link.href)
      return true
    },
    responseOpenHtml: unavailable,
    responseOpenPage: unavailable,
    async responseRevealHeaders({ response: id }) {
      return received(core.response(id)).map((header) => ({ ...header, masked: false, value: header.masked ? 'session=8c1f; Path=/; HttpOnly; Secure' : header.value }))
    },
    // Ce cœur garde toutes ses réponses.
    responseReopen: async () => {},
    async responseClear({ response: id }) {
      core.responses.delete(id)
    },
  }) satisfies Partial<Commands>

const plainHeader = (name: string, value: string): Header => ({ name, value, masked: false, origin: null })

function received({ contentType, body, size, status }: Answer): Array<Header> {
  return [
    ...(contentType ? [plainHeader('content-type', contentType), plainHeader('content-length', String(size ?? body.length))] : []),
    ...(status === 201 ? [plainHeader('location', '/clients/4182')] : []),
    plainHeader('date', 'Wed, 23 Dec 2026 13:32:07 GMT'),
    plainHeader('cache-control', 'no-store'),
    plainHeader('x-request-id', '3f0c6a1e-8b52-4d0e-9a47-5c1be2f7d960'),
    { ...plainHeader('set-cookie', '•••'), masked: true },
    plainHeader('vary', 'Accept-Encoding'),
  ]
}

/** Chemin de cet envoi, et ce qui l'a choisi. */
function route({ options }: Core, { proxy, proxyByScript }: ReturnType<typeof preview>): Pick<Exchange, 'proxy' | 'proxySource' | 'scriptSkipped'> {
  if (!proxyByScript) return { proxy: proxy?.address ?? null, proxySource: proxy && 'chosen', scriptSkipped: null }
  if (options.has('skipped')) return { proxy: null, proxySource: null, scriptSkipped: failure('net.proxy_script_unread', { place: 'pac.interne.example' }) }
  return { proxy: 'proxy.interne.example:3128', proxySource: 'script', scriptSkipped: null }
}

type Answered = { sent: ReturnType<typeof preview>; given: Answer; environment: Exchange['environment']; sentAt: number; isInsecure?: boolean }
/** Range cette réponse, et rend ce que l'écran en montre. */
export function answered(core: Core, { sent, given, environment, sentAt, isInsecure = false }: Answered, results: Pick<Exchange, 'checks' | 'journal' | 'page'>): Exchange {
  const id = core.nextId('reponse')
  core.responses.set(id, given)
  return { ...exchange(id, sent, given, environment, sentAt, isInsecure), ...route(core, sent), ...results, proxySetAside: core.settings.proxy.mode === 'manual' && isThisMachine(sent.address) }
}

function exchange(id: string, sent: ReturnType<typeof preview>, given: Answer, environment: Exchange['environment'], sentAt: number, isInsecure: boolean): Omit<Exchange, 'proxy' | 'proxySource' | 'scriptSkipped' | 'proxySetAside' | 'checks' | 'journal' | 'page'> {
  const isPlain = sent.address.startsWith('http:')
  const [dns, connect, tls, send, wait, download] = given.phases
  const size = given.size ?? new TextEncoder().encode(given.body).length
  return {
    response: id,
    environment,
    sentAt,
    method: sent.method,
    address: sent.address,
    sent: sent.headers,
    version: isPlain ? 'HTTP/1.1' : 'HTTP/2',
    status: given.status,
    reason: given.reason,
    headers: received(given),
    discarded: 0,
    timings: { dns, connect, proxy: null, tls: isPlain ? null : tls, send, wait, download, total: dns + connect + (isPlain ? 0 : tls) + send + wait + download },
    remote: isPlain ? '127.0.0.1:8080' : '192.0.2.24:443',
    tls: isPlain ? null : { version: 'TLS 1.3', cipher: 'TLS_AES_256_GCM_SHA384', ignored: isInsecure ? expired('recette.boutique.example', '443') : null },
    login: null,
    proxyLogin: null,
    clientCertificate: null,
    certificateUnasked: null,
    redirects: [],
    wireSize: size,
    size,
    contentType: given.contentType || null,
    body: given.kind,
    endUnconfirmed: false,
  }
}
