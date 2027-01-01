// État de la fenêtre : relie les magasins au cœur. Aucun composant n'appelle le cœur sans passer par ici ou par
// `actions.ts`, sauf pour lire le corps d'une réponse.

import { SvelteMap, SvelteSet } from 'svelte/reactivity'
import type { Api, AppEvent, Collection, CollectionId, Doc, DocId, Failure, RelPath, RequestFile, Settings, Tab, TreeNode, Vault } from '../api'
import { failureOf } from '../api/failure'
import { currentBody } from '../body'
import { environmentLook, type Scheme } from '../color'
import { failureText, type Key, setLanguage, t } from '../i18n.svelte'
import { type Part, PARTS } from '../places'
import { allRows, rowKey } from '../tree'
import { Completer } from './completer.svelte'
import { Contexts } from './contexts.svelte'
import { Dialogs } from './dialogs.svelte'
import { Documents, type OpenDocument } from './documents.svelte'
import { type Cited, Gate } from './gate.svelte'
import type { Importing } from './importing.svelte'
import type { Held } from './held.svelte'
import { Layout } from './layout.svelte'
import type { Naming } from './naming'
import { Popups } from './popups.svelte'
import type { Sheet } from './sheets'
import { Sends } from './sends.svelte'
import { Series } from './series.svelte'
import { Tabs } from './tabs.svelte'
import { TokenRequests } from './tokens.svelte'

export type ResponseTab = 'body' | 'headers' | 'timeline' | 'checks'

const DEFAULT_SETTINGS: Settings = {
  language: 'system',
  theme: 'dark',
  zoom: 100,
  temporaryTabs: true,
  globalVariables: '',
  timeoutMs: 30_000,
  followRedirects: true,
  maxRedirects: 5,
  verifyTls: true,
  certificateAuthority: null,
  clientCertificates: [],
  proxy: { mode: 'system', protocol: 'http', host: '', port: null, username: '', hasPassword: false, method: 'basic', bypass: [], script: '' },
}

/** Temps laissé au coffre pendant une fermeture : Rust ferme de toute façon au bout de 2 s. */
const STORE_LIMIT_MS = 1200

/** Vide si le document ne se montre pas en formulaire : texte, illisible ou mal typé. */
export const requestFile = (doc: OpenDocument | null) => (doc && !doc.misshapen ? doc.value : {}) as RequestFile
export const methodOf = (doc: OpenDocument) => String(requestFile(doc).http?.method ?? 'GET')

const activeEnvironment = (collection: Collection | null) =>
  collection?.environments.find((environment) => environment.path === collection.environment) ?? null

export class Workspace {
  readonly api: Api
  phase = $state<'starting' | 'ready' | 'failed'>('starting')
  startFailure = $state.raw<unknown>(null)
  settings = $state.raw<Settings>(DEFAULT_SETTINGS)
  systemScheme = $state<Scheme>('dark')
  collections = $state.raw<Array<Collection>>([])
  readonly trees = new SvelteMap<CollectionId, Array<TreeNode>>()
  /** Lignes de l'arbre, repliées ou non. Une seule fois pour tous : les préparer coûte sur 10 000 lignes. */
  readonly rows = $derived(allRows(this.collections.map((collection) => ({ collection, nodes: this.trees.get(collection.id) ?? [] }))))
  vault = $state.raw<Vault>({ type: 'opening' })
  /** Échecs de fond, chacun dans un bandeau. */
  failures = $state.raw<Array<Failure>>([])
  responseTab = $state<ResponseTab>('body')
  /** Document à ranger : ouvre la fenêtre « Enregistrer sous ». */
  savingAs = $state.raw<OpenDocument | null>(null)
  isSearching = $state(false)
  /** Fenêtre de l'application elle-même : réglages, cookies ou import. */
  sheet = $state.raw<Sheet | null>(null)
  /** Peut encore s'annuler. */
  lastImport = $state.raw<Importing | null>(null)
  version = ''
  /** Variable dont on change la valeur, ou passage que l'on nomme. */
  naming = $state.raw<Naming | null>(null)
  /** Enregistrements refusés pour un conflit : le bandeau prend alors le focus. */
  refusals = $state(0)
  /** Élément coupé dans l'arbre, en attendant d'être collé. */
  cut = $state.raw<{ collection: CollectionId; path: RelPath } | null>(null)
  /** Arbres dont la première lecture est en cours : ni vides, ni complets. */
  readonly readingTrees = new SvelteSet<CollectionId>()
  /** Collections injoignables dont un nouvel essai est en cours. */
  readonly retrying = new SvelteSet<CollectionId>()
  /** Ce qu'une commande curl demandait et que la requête ouverte ne fait pas, par document. */
  readonly leftOut = new SvelteMap<DocId, Array<string>>()
  /** Collections dont la question sur les secrets attend : « Plus tard ». */
  readonly postponed = new SvelteSet<CollectionId>()

  readonly tabs = new Tabs()
  readonly sends = new Sends()
  readonly series = new Series()
  readonly tokens = new TokenRequests()
  readonly dialogs = new Dialogs()
  readonly popups = new Popups()
  readonly completer = new Completer(
    () => (this.doc ? this.contexts.of(this.doc.id).variables : null),
    ({ text, variable }) => this.dialogs.announce(variable?.name ?? text),
  )
  readonly gate = new Gate(() => ({ vault: this.vault, isClosing: this.#isClosing, collectionOf: (cited) => this.#collectionCited(cited) }))
  readonly layout: Layout
  readonly documents: Documents
  readonly contexts: Contexts
  /** Valeurs pas encore au coffre. */
  readonly unstored = new Set<Held>()
  /**
   * Ce que l'on retrouve en revenant sur un document : annulations, curseurs, défilements, réponses repliées, corps des
   * autres types. La clé commence par le document, qui l'emporte en se fermant.
   */
  readonly kept = new Map<string, unknown>()
  /** Environnement quitté pour la production, par collection : « Revenir à Recette ». */
  readonly previousEnvironment = new Map<CollectionId, RelPath | null>()
  /** Volet affiché, par document. */
  #parts = new SvelteMap<DocId, Part>()
  #isClosing = false
  #closing = 0
  /** Dernière demande d'ouverture ou de changement d'onglet : une réponse plus ancienne ne prend pas l'écran. */
  #wish = 0
  /** Dernière lecture demandée de chaque arbre. */
  #treeReads = new Map<CollectionId, number>()
  /** Fermetures demandées, par document. Finies ou non : un identifiant ne resert jamais. */
  #closings = new Map<DocId, Promise<unknown>>()
  #storing: Promise<unknown> = Promise.resolve()
  #settingsWrite: Promise<unknown> = Promise.resolve()

  constructor(api: Api) {
    this.api = api = this.gate.guard(api)
    this.documents = new Documents(api, (doc, isReceived) => this.#changed(doc, isReceived), (failure) => this.report(failure))
    this.contexts = new Contexts(api, this.documents, (doc) => this.collectionOf(doc)?.environment ?? null)
    this.layout = new Layout(() => this.#saveSession())
  }

  // ---- Lecture

  get scheme(): Scheme {
    return this.settings.theme === 'system' ? this.systemScheme : this.settings.theme
  }
  get doc(): OpenDocument | null {
    return this.documents.get(this.tabs.active)
  }
  /** Rust pose la question, et retient l'accord. */
  playsScripts(doc: OpenDocument | null): boolean {
    return (this.collectionOf(doc)?.scripts ?? 'off') !== 'off'
  }

  collectionOf(doc: OpenDocument | null): Collection | null {
    return this.collections.find((collection) => collection.id === doc?.collection) ?? null
  }
  /** Collection que vise une commande. Un import ne cite que son plan : sa destination est dans son dialogue. */
  #collectionCited({ doc, collection, plan }: Cited): CollectionId | null {
    if (plan) return this.sheet?.kind === 'import' ? this.sheet.importing.to.collection : null
    return collection ?? this.documents.get(doc ?? null)?.collection ?? null
  }
  /** Collection de l'onglet affiché ; sans onglet, ou tant qu'il n'est pas lu, la première ouverte. */
  get collection(): Collection | null {
    return this.doc ? this.collectionOf(this.doc) : (this.collections[0] ?? null)
  }
  get environment() {
    return activeEnvironment(this.collection)
  }
  environmentOf(doc: OpenDocument) {
    return activeEnvironment(this.collectionOf(doc))
  }
  /** Volet choisi du document affiché. */
  get requestTab(): Part {
    return (this.doc && (this.#parts.get(this.doc.id) ?? PARTS[this.doc.kind][0])) ?? 'params'
  }
  set requestTab(part: Part) {
    if (this.doc) this.#parts.set(this.doc.id, part)
  }
  get look() {
    return environmentLook(this.environment, this.scheme)
  }
  get environmentName() {
    return this.environment?.name ?? t('ui.environment.none')
  }
  get unsaved() {
    return this.documents.all.filter((doc) => doc.isModified && this.tabs.has(doc.id))
  }
  /** Noms des dossiers qui mènent au document, collection comprise. */
  crumbs({ collection: id, path, name }: Pick<Tab, 'collection' | 'path' | 'name'>): Array<string> {
    const collection = this.collections.find((other) => other.id === id)
    if (!collection || !path) return [name]
    const folders = (this.trees.get(collection.id) ?? []).filter((node) => node.kind === 'folder' && path.startsWith(`${node.path}/`))
    return [collection.name, ...folders.map((folder) => folder.name), name]
  }

  // ---- Démarrage et événements

  async boot() {
    try {
      const startup = await this.api.start((event) => this.#receive(event))
      setLanguage(startup.settings.language === 'system' ? startup.language : startup.settings.language)
      this.settings = startup.settings
      this.version = startup.version
      this.failures = startup.failures
      if (startup.failures.length) this.dialogs.announce(startup.failures.map(failureText).join(' '))
      this.collections = startup.collections
      this.tabs.restore(startup.session)
      this.layout.restore(startup.session)
      this.systemLanguage = startup.language
      this.phase = 'ready'
    } catch (reason) {
      this.startFailure = reason
      this.phase = 'failed'
    }
  }
  systemLanguage: 'fr' | 'en' = 'fr'

  /** Contenu de l'onglet actif, après la première image. */
  async loadActive(): Promise<OpenDocument | null> {
    return this.tabs.active === null ? null : this.load(this.tabs.active)
  }

  #receive(event: AppEvent) {
    switch (event.type) {
      case 'collectionChanged':
        return this.#receiveCollection(event.collection)
      case 'treeChanged':
        return void this.loadTree(event.collection)
      case 'docChanged':
        return void this.documents.receive(event.doc)
      case 'variablesChanged':
        return void this.refreshContext()
      case 'vaultChanged':
        this.vault = event.vault
        return void this.refreshContext()
      case 'sendProgress':
        this.tokens.progress(event.send, event.phase)
        this.series.progress(event.send, event.phase)
        // À lui d'agir, ailleurs qu'ici : un lecteur d'écran ne verrait pas l'attente changer de sens.
        if (event.phase === 'authorize') this.dialogs.announce(t('ui.token.browser'))
        return this.sends.progress(event.send, event.phase, event.at)
      case 'sendQuestion':
        return void this.#answer(event.send, event.request, event.names)
      case 'seriesEntry':
        return this.series.receive(event.send, event.entry)
      case 'importProgress': {
        const { plan, written, total } = event
        const importing = this.sheet?.kind === 'import' ? this.sheet.importing : null
        // La dernière peut arriver après la réponse d'`importApply`.
        if (importing?.isBusy && importing.plan.id === plan) importing.progress = { written, total }
        return
      }
      case 'backgroundFailure':
        return this.report(event.failure)
      case 'closing':
        return void this.#quit(event.rank)
    }
  }

  /** Une requête qu'un script appelle attend ces valeurs. Une seule manque : tout l'envoi s'arrête. */
  async #answer(send: string, request: string, names: Array<string>) {
    const values: Array<string> = []
    for (const name of names) {
      const value = await this.dialogs.askValue(name, request)
      if (value === null) return void this.attempt(this.api.sendAnswer({ send, values: null }))
      values.push(value)
    }
    await this.attempt(this.api.sendAnswer({ send, values }))
  }

  #receiveCollection(collection: Collection) {
    const at = this.collections.findIndex((other) => other.id === collection.id)
    const before = this.collections[at]
    this.collections = at < 0 ? [...this.collections, collection] : this.collections.with(at, collection)
    const { type } = collection.state
    const isThere = type !== 'loading' && type !== 'unreachable'
    if (isThere && !this.trees.has(collection.id)) void this.loadTree(collection.id)
    // De retour, elle peut enfin montrer l'onglet qui l'attendait.
    if (isThere && this.waiting?.id === collection.id) void this.loadActive()
    if (type !== before?.state.type && (type === 'copied' || type === 'renewed')) this.dialogs.announce(t(`ui.identity.${type}`, { name: collection.name }))
    if (before?.environment !== collection.environment) void this.refreshContext()
  }

  /** Collection de l'onglet affiché, tant qu'il n'a pas pu être lu. */
  get waiting(): Collection | null {
    if (this.doc) return null
    const tab = this.tabs.list.find((other) => other.doc === this.tabs.active)
    return this.collections.find((collection) => collection.id === tab?.collection) ?? null
  }

  /** Dossier injoignable : le reste de l'application continue pendant ce nouvel essai. */
  async retry(collection: CollectionId) {
    if (this.retrying.has(collection)) return
    this.retrying.add(collection)
    await this.attempt(this.api.collectionRetry({ collection }))
    this.retrying.delete(collection)
  }

  async loadTree(collection: CollectionId) {
    const rank = (this.#treeReads.get(collection) ?? 0) + 1
    this.#treeReads.set(collection, rank)
    if (!this.trees.has(collection)) this.readingTrees.add(collection)
    try {
      const tree = await this.api.collectionTree({ collection })
      if (this.#treeReads.get(collection) === rank) this.trees.set(collection, tree)
    } catch (reason) {
      this.report(failureOf(reason))
    } finally {
      if (this.#treeReads.get(collection) === rank) this.readingTrees.delete(collection)
    }
  }

  async refreshContext() {
    if (this.doc) await this.contexts.refresh(this.doc)
  }

  async #quit(rank: number) {
    this.#isClosing = true
    this.#closing = rank
    // Un brouillon refusé est déjà signalé : la fermeture ne l'attend pas. Les frappes d'abord : un coffre qui attend son
    // propriétaire ne doit pas les retenir.
    await this.documents.flushAll().catch(() => {})
    await Promise.race([this.settle(), new Promise((done) => setTimeout(done, STORE_LIMIT_MS))])
    await this.documents.flushAll().catch(() => {})
    await this.layout.flush()
    // Une valeur qui attend encore ne vit qu'ici : sans `appQuit`, Rust demande s'il faut fermer quand même.
    const isLosing = [...this.unstored].some(({ slot }) => !slot.isInDocument?.())
    if (!isLosing) await this.api.appQuit({ rank })
    // L'utilisateur a pu préférer rester : le coffre se demande de nouveau. Pas si une autre fermeture est venue entre-temps.
    if (this.#closing === rank) this.#isClosing = false
  }

  async #saveSession() {
    const session = this.layout.toSession(this.tabs, this.collections.map((collection) => collection.id))
    await this.api.sessionSave({ session }).catch((reason) => this.report(failureOf(reason)))
  }

  /** `isReceived` : lu ou relu par Rust, ses variables ont pu changer aussi. */
  #changed(doc: OpenDocument, isReceived: boolean) {
    this.tabs.describe(this.#tabOf(doc))
    if (doc.isModified) this.tabs.keep(doc.id)
    if (isReceived) this.sends.file(doc)
    // Au départ, le volet qui a quelque chose à montrer. Décidé une fois : vider le corps ne fait pas quitter le sien.
    if (doc.kind === 'request' && !this.#parts.has(doc.id) && doc.content.type === 'value' && !doc.misshapen)
      this.#parts.set(doc.id, currentBody(requestFile(doc)).type === 'none' ? 'params' : 'body')
    this.contexts.schedule(doc, isReceived)
  }

  #tabOf({ id, collection, path, name, kind, content }: OpenDocument | Doc): Omit<Tab, 'temporary'> {
    const isRequest = kind === 'request' && content.type === 'value'
    const method = isRequest ? String((content.value as RequestFile).http?.method ?? 'GET') : ''
    return { doc: id, collection, path, name, method }
  }

  // ---- Messages

  report(failure: Failure) {
    const isKnown = this.failures.some((other) => failureText(other) === failureText(failure))
    if (isKnown) return
    this.failures = [...this.failures, failure]
    this.dialogs.announce(failureText(failure))
  }
  dismiss(failure: Failure) {
    this.failures = this.failures.filter((other) => other !== failure)
  }
  say(key: Key, params: Record<string, string | number> = {}) {
    this.dialogs.say(t(key, params))
  }
  /** Exécute une commande ; un échec se dit dans la barre d'état. `null` : échec. */
  async attempt<Result>(command: Promise<Result>): Promise<Result | null> {
    try {
      return await command
    } catch (reason) {
      this.dialogs.fail(failureText(failureOf(reason)))
      return null
    }
  }

  /** Range les secrets en cours de frappe : Ctrl+Entrée ne quitte pas le champ. Sans document : tous. `lost` : abandonnés, faute de champ. */
  async #store(doc?: DocId): Promise<{ refused: Array<Held>; lost: Array<string> }> {
    const refused: Array<Held> = []
    const lost: Array<string> = []
    for (const held of [...this.unstored]) {
      if (doc !== undefined && held.slot.doc !== doc) continue
      if (!(await held.store())) refused.push(held)
      else if (held.dropped) lost.push(held.dropped)
    }
    return { refused, lost }
  }

  /**
   * À appeler avant d'agir. `null` : renoncer. La raison se redit à chaque geste, le champ peut être hors de l'écran.
   * Sinon, ce qui a été abandonné : déjà dit, mais à redire avec le message du geste, qui le couvrirait.
   */
  async settle(doc?: DocId): Promise<Array<string> | null> {
    const { refused, lost } = await this.#store(doc)
    if (!refused[0]) return lost
    this.dialogs.fail(refused[0].refusal, lost)
    return null
  }

  /** Abandonne les valeurs que ce document gardait hors du coffre. */
  #drop(doc: DocId) {
    for (const held of [...this.unstored]) if (held.slot.doc === doc) held.set(null)
  }

  /** Un secret à la fois : le nom créé pour l'un doit être connu quand l'autre cherche un nom libre. */
  inTurn<Result>(task: () => Promise<Result>): Promise<Result> {
    const next = this.#storing.then(task)
    this.#storing = next.catch(() => {})
    return next
  }

  // ---- Documents et onglets

  /** Lit un document retrouvé au démarrage, puis ses variables. */
  async load(id: DocId): Promise<OpenDocument | null> {
    const open = this.documents.get(id)
    if (open) return open
    const reading = this.api.docRead({ doc: id }).catch((reason) => {
      const { code } = failureOf(reason)
      // Dossier muet, ou absent : l'écran le dit à la place du document, avec « Réessayer ».
      if (['store.unreachable', 'store.not_collection'].includes(code)) return null
      // Rust l'a oublié : son fichier est perdu, et rien ne restait à garder.
      if (code === 'ui.doc_gone') void this.discard(id)
      throw reason
    })
    const received = await this.attempt(reading)
    if (!received) return null
    const doc = this.documents.receive(received)
    void this.contexts.refresh(doc)
    return doc
  }

  /** Rend le document, `null` s'il n'a pas pu être lu ou si un autre a été demandé depuis. */
  async activate(id: DocId): Promise<OpenDocument | null> {
    const wish = ++this.#wish
    this.tabs.active = id
    this.layout.changed()
    const doc = await this.load(id)
    if (!doc || wish !== this.#wish) return null
    void this.contexts.refresh(doc)
    return doc
  }

  /** Rend le document affiché, `null` s'il n'a pas pu s'ouvrir ou si un autre a été demandé depuis. */
  async open(collection: CollectionId, path: RelPath, temporary: boolean): Promise<OpenDocument | null> {
    const wish = ++this.#wish
    const read = () => this.attempt(this.api.docOpen({ collection, path }))
    let received = await read()
    // Rouverte pendant sa fermeture, son dernier brouillon encore en route : ce document-là disparaît.
    const closing = received && this.#closings.get(received.id)
    if (closing) {
      await closing
      received = await read()
    }
    if (!received) return null
    const node = this.trees.get(collection)?.find((other) => other.path === path)
    // Les autres protocoles arrivent en phase 7 : d'ici là, leurs fichiers s'ouvrent en texte.
    const isForm = received.kind !== 'request' || received.content.type !== 'value' || !node || node.kind === 'http'
    const doc = isForm ? received : await this.attempt(this.api.docAsText({ doc: received.id }))
    if (!doc) return null
    if (wish === this.#wish) return this.show(this.documents.receive(doc), temporary)
    // Trop tard : l'utilisateur est ailleurs, peut-être en train de taper. Un clic de passage ne laisse rien ; l'onglet
    // demandé pour rester s'ouvre derrière.
    if (!temporary || doc.state !== 'saved') this.tabs.openBehind({ ...this.#tabOf(this.documents.receive(doc)), temporary })
    return null
  }

  async show(doc: OpenDocument, temporary = false): Promise<OpenDocument> {
    this.#wish++
    const replaced = this.tabs.open({ ...this.#tabOf(doc), temporary: temporary && !doc.isModified })
    this.layout.changed()
    if (replaced) await this.#forget(replaced)
    // Sans l'attendre : l'appelant pose le focus, et l'utilisateur tape déjà.
    void this.contexts.refresh(doc)
    return doc
  }

  /** Oublie un document et tout ce qui s'y rattache. */
  async #forget(id: DocId) {
    // D'abord : ses champs, en quittant la page, ne doivent plus rien envoyer au coffre.
    this.#drop(id)
    const asking = this.tokens.of(id).asking
    if (asking) void this.attempt(this.api.sendCancel({ send: asking.id }))
    const cancelling = this.sends.of(id).current || this.series.of(id).isRunning ? this.cancel(id) : Promise.resolve()
    const closing = cancelling.then(() => this.attempt(this.documents.close(id)))
    this.#closings.set(id, closing)
    await closing
    this.contexts.forget(id)
    this.sends.forget(id)
    this.series.forget(id)
    this.tokens.forget(id)
    this.#parts.delete(id)
    this.leftOut.delete(id)
    for (const key of this.kept.keys()) if (key.startsWith(id)) this.kept.delete(key)
  }

  /** Son envoi, ou sa série. */
  async cancel(id: DocId) {
    const send = this.sends.cancel(id) ?? this.series.cancel(id)
    if (send) await this.attempt(this.api.sendCancel({ send }))
  }

  /** Faux : l'utilisateur a renoncé. */
  async close(id: DocId): Promise<boolean> {
    const { refused, lost } = await this.#store(id)
    if (refused.length && !(await this.#mayDrop(refused))) return false
    const doc = await this.load(id)
    if (doc?.isModified) {
      const choice = await this.dialogs.ask({
        title: t('ui.close.title', { name: doc.name }),
        text: t('ui.close.text'),
        choices: [
          { id: 'cancel', label: t('ui.action.cancel'), style: 'quiet', keys: ['Escape'] },
          { id: 'discard', label: t('ui.close.discard') },
          { id: 'save', label: t('ui.action.save'), style: 'strong', keys: ['Enter'] },
        ],
        initial: 'save',
      })
      if (choice === null || choice === 'cancel') return false
      this.#drop(id)
      if (choice === 'save' && !(await this.save(doc, lost))) return false
    }
    await this.discard(id)
    return true
  }

  /** Un coffre qui refuse toujours, faute de trousseau, ne doit pas rendre l'onglet impossible à fermer. */
  async #mayDrop(refused: Array<Held>) {
    const choice = await this.dialogs.ask({
      title: t('ui.secret.close_title', { name: this.documents.get(refused[0]!.slot.doc)?.name ?? '' }),
      text: `${refused.map((held) => held.refusal).join(' ')} ${t('ui.secret.close_text')}`,
      choices: [
        { id: 'cancel', label: t('ui.action.cancel'), keys: ['Escape'] },
        { id: 'drop', label: t('ui.secret.close_drop'), style: 'strong' },
      ],
      initial: 'cancel',
      warning: 'alert',
    })
    // La barre d'état dit peut-être encore que la valeur attend dans son champ.
    if (choice === 'drop') this.dialogs.dismiss()
    return choice === 'drop'
  }

  /** Ferme sans rien demander. */
  async discard(id: DocId) {
    this.tabs.close(id)
    this.layout.changed()
    await this.#forget(id)
    const next = await this.loadActive()
    // L'environnement a pu changer depuis sa lecture.
    if (next) void this.contexts.refresh(next)
  }

  /** Vrai si le document est à l'abri dans son fichier, frappes arrivées pendant l'écriture comprises. `before` : valeurs déjà abandonnées par ce geste. */
  async save(doc: OpenDocument, before: Array<string> = []): Promise<boolean> {
    const lost = await this.settle(doc.id)
    if (!lost) return false
    if (doc.path === null) {
      this.savingAs = doc
      return false
    }
    if (doc.state === 'deleted' && !(await this.#mayRecreate(doc))) return false
    return this.#write(doc, [...before, ...lost])
  }

  async #write(doc: OpenDocument, lost: Array<string>, rewrite = false): Promise<boolean> {
    try {
      await this.documents.flush(doc.id)
      const saved = await this.api.docSave({ doc: doc.id, revision: doc.confided, rewrite })
      this.documents.receive(saved)
      if (saved.state === 'conflict') {
        this.dialogs.fail(doc.kind === 'request' ? t('ui.conflict.not_saved') : t('ui.conflict.nothing_saved'), lost)
        this.refusals++
      } else this.dialogs.say(t(doc.kind === 'request' ? 'ui.save.done' : 'ui.save.done_other', { name: doc.name }), lost)
      return doc.state === 'saved'
    } catch (reason) {
      const failure = failureOf(reason)
      if (failure.code === 'yaml.not_reproduced' && (await this.#mayRewrite(failure))) return this.#write(doc, lost, true)
      if (failure.code === 'ui.parent_missing') this.savingAs = doc
      else if (failure.code !== 'yaml.not_reproduced') this.dialogs.fail(failureText(failure), lost)
      return false
    }
  }

  async #mayRecreate(doc: OpenDocument) {
    const choice = await this.dialogs.ask({
      title: t('ui.recreate.title', { name: doc.name }),
      text: t('ui.recreate.text'),
      choices: [
        { id: 'cancel', label: t('ui.action.cancel'), keys: ['Escape'] },
        { id: 'recreate', label: t('ui.recreate.confirm'), style: 'strong', keys: ['Enter'] },
      ],
      initial: 'recreate',
    })
    return choice === 'recreate'
  }

  async #mayRewrite(failure: Failure) {
    const choice = await this.dialogs.ask({
      title: t('ui.rewrite.title'),
      text: `${failureText(failure)} ${t('ui.rewrite.text')}`,
      choices: [
        { id: 'cancel', label: t('ui.action.cancel'), keys: ['Escape'] },
        { id: 'rewrite', label: t('ui.rewrite.confirm'), style: 'strong' },
      ],
      initial: 'cancel',
      warning: 'alert',
    })
    return choice === 'rewrite'
  }

  async saveAs(doc: OpenDocument, collection: CollectionId, parent: RelPath, name: string): Promise<Failure | null> {
    try {
      await this.documents.flush(doc.id)
      const saved = await this.api.docSaveAs({ doc: doc.id, revision: doc.confided, collection, parent, name })
      this.documents.receive(saved)
      this.layout.expanded.add(rowKey(collection, parent))
      this.savingAs = null
      this.say('ui.save.done', { name })
      void this.contexts.refresh(doc)
      return null
    } catch (reason) {
      return failureOf(reason)
    }
  }

  /** Visible tout de suite, écrit à la suite : deux gestes rapprochés partent chacun du résultat du précédent. */
  async saveSettings(change: Partial<Settings>) {
    this.#apply({ ...this.settings, ...change })
    await this.attempt(this.writeSettings())
  }

  /** Rejette, sans appliquer `change`, si rien n'a pu être écrit. `proxyPassword` : comme pour `settingsSave`. */
  writeSettings(change: Partial<Settings> = {}, proxyPassword: string | null = null): Promise<void> {
    const writing = this.#settingsWrite.then(async () => {
      const before = this.settings
      const saved = await this.api.settingsSave({ settings: { ...before, ...change }, proxyPassword })
      if (before.globalVariables !== saved.globalVariables) this.contexts.invalidate()
      // Le coffre a pu se faire attendre : un autre réglage changé depuis reste, et part à la suite.
      this.#apply(before === this.settings ? saved : { ...this.settings, ...change, proxy: saved.proxy, clientCertificates: saved.clientCertificates })
    })
    this.#settingsWrite = writing.catch(() => {})
    return writing
  }

  #apply(settings: Settings) {
    this.settings = settings
    setLanguage(settings.language === 'system' ? this.systemLanguage : settings.language)
  }
}
