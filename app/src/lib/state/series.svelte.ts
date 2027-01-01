// Exécution en série d'un dossier ou d'une collection : une à la fois par document. Rust joue ; ici, ce que l'on a choisi de jouer
// et le bilan, au fur et à mesure.

import { tick } from 'svelte'
import { SvelteMap, SvelteSet } from 'svelte/reactivity'
import type { CollectionId, DocId, Environment, Exchange, Failure, Phase, RelPath, ReportFormat, SendId, SeriesData, SeriesEntry, SeriesItem, SeriesOrder, SeriesOutcome, SeriesSummary } from '../api'
import { failureOf } from '../api/failure'
import { failureText, number, plural, t } from '../i18n.svelte'
import { inOrder, isKept, isUnchecked, placed, SERIES_LIMITS, type SeriesFilter, SeriesLines, type SeriesNumber, type SeriesView, wholeOf } from '../series'
import { relocated } from '../tree'
import { cancelChoice } from './dialogs.svelte'
import type { OpenDocument } from './documents.svelte'
import type { Workspace } from './workspace.svelte'

/** Les résultats arrivent par centaines à la seconde : l'écran les prend ensemble. */
const SHOW_MS = 40
const NUMBERS: Array<SeriesNumber> = ['iterations', 'delay', 'lanes']

export type SeriesCounts = Record<SeriesOutcome, number>
type Viewed = {
  entry: SeriesEntry
  /** `undefined` : pas encore lue ; `null` : aucune, ou plus gardée. */
  exchange: Exchange | null | undefined
}

/** Une série lancée, et son bilan. */
export class SeriesRun {
  readonly send: SendId = crypto.randomUUID()
  /** `null` : Rust pose encore ses questions. */
  startedAt = $state<number | null>(null)
  readonly order: SeriesOrder
  /** Celui de cette série, même si l'écran a changé depuis. */
  readonly environment: Environment | null
  /** Requêtes prévues. Un saut demandé par un script peut en jouer plus, ou moins. */
  readonly total: number
  summary = $state.raw<SeriesSummary | null>(null)
  /** Elle n'a pas pu se jouer. */
  failure = $state.raw<Failure | null>(null)
  view = $state<SeriesView>('all')
  viewed = $state.raw<Viewed | null>(null)
  /** Ligne choisie de la liste, au clavier comme au clic. */
  active = $state.raw<SeriesEntry | null>(null)
  isStopping = $state(false)
  /** Une demande de jeton attend l'accord de l'utilisateur dans son navigateur. */
  isBrowsing = $state(false)
  /** Défilement de la liste, retrouvé au retour d'un détail. */
  scrollTop = 0
  /** Une liste que l'on regarde se remplir suit sa dernière ligne, sauf si l'on a remonté. */
  isAtEnd = true
  #entries: Array<SeriesEntry> = []
  #lines = this.#sorted()
  #counts: SeriesCounts = { passed: 0, failed: 0, skipped: 0, notRun: 0 }
  #version = $state(0)
  #timer: ReturnType<typeof setTimeout> | null = null

  constructor(order: SeriesOrder, environment: Environment | null, rows: number) {
    this.order = order
    this.environment = environment
    this.total = order.items.length * (order.data ? rows : order.iterations)
  }

  get isRunning() {
    return !this.summary && !this.failure
  }
  /** Arrêtée par l'utilisateur : ni une réussite, ni un échec. */
  get isCancelled() {
    return this.failure?.code === 'ui.cancelled' || this.summary?.stop?.type === 'cancelled'
  }
  /** Plusieurs itérations : chaque ligne dit la sienne. */
  get isRepeated() {
    return this.total > this.order.items.length
  }
  /** Du bilan s'il est là : les itérations jamais commencées n'y sont que comptées. */
  get counts(): SeriesCounts {
    void this.#version
    return this.summary ?? { ...this.#counts }
  }
  get done() {
    void this.#version
    return this.#entries.length
  }
  /** Lignes de cette vue. Un objet neuf à chaque lecture : la liste, elle, ne se recopie pas. */
  lines(view: SeriesView) {
    void this.#version
    const { list, height } = this.#lines[view]
    return { source: this.#lines[view], count: list.length, height }
  }

  /** Une autre vue se lit depuis son début. */
  show(view: SeriesView) {
    if (view !== this.view) Object.assign(this, { scrollTop: 0, isAtEnd: false })
    this.view = view
  }

  receive(entry: SeriesEntry) {
    this.#entries.push(entry)
    this.#counts[entry.outcome]++
    this.#push(this.#lines, entry)
    this.#timer ??= setTimeout(() => this.#refresh(), SHOW_MS)
  }

  /** Une autre itération peut finir pendant que le navigateur attend pour celle-ci : Rust dit quand il n'attend plus. */
  progress(phase: Phase) {
    this.startedAt ??= Date.now()
    this.isBrowsing = phase === 'authorize'
  }

  finish(summary: SeriesSummary) {
    // De front, les itérations arrivent mêlées : finies, elles se lisent l'une après l'autre, comme dans le rapport.
    if (this.order.lanes > 1) this.#lines = this.#sorted()
    this.summary = summary
    this.isBrowsing = false
    this.#refresh()
  }

  fail(failure: Failure) {
    this.failure = failure
    this.isBrowsing = false
    this.#refresh()
  }

  #refresh() {
    if (this.#timer) clearTimeout(this.#timer)
    this.#timer = null
    this.#version++
  }
  #push(lines: Record<SeriesView, SeriesLines>, entry: SeriesEntry) {
    lines.all.push(entry)
    if (entry.outcome === 'failed') lines.failed.push(entry)
    if (isUnchecked(entry)) lines.unchecked.push(entry)
  }
  #sorted() {
    const lines: Record<SeriesView, SeriesLines> = { all: new SeriesLines(), failed: new SeriesLines(), unchecked: new SeriesLines() }
    for (const entry of this.#entries.toSorted((a, b) => a.iteration - b.iteration)) this.#push(lines, entry)
    return lines
  }
}

/** Ce qui est prêt à jouer pour un document, et sa dernière série. */
export class DocumentSeries {
  /** `null` : pas encore lues. */
  items = $state.raw<Array<SeriesItem> | null>(null)
  /** Ce que ce dossier contient et qui ne s'envoie pas. */
  aside = $state.raw<Array<RelPath>>([])
  unread = $state.raw<Failure | null>(null)
  /** `null` : l'ordre de l'arbre. */
  order = $state.raw<Array<RelPath> | null>(null)
  /** Décochées. */
  readonly off = new SvelteSet<RelPath>()
  filter = $state<SeriesFilter>({ tags: [], without: [], testedOnly: false })
  /** Tels que tapés. */
  numbers = $state<Record<SeriesNumber, string>>({ iterations: '1', delay: '0', lanes: '1' })
  bail = $state(false)
  failOnStatus = $state(false)
  data = $state.raw<SeriesData | null>(null)
  dataFailure = $state.raw<Failure | null>(null)
  /** Options dépliées. */
  isOpen = $state(false)
  run = $state.raw<SeriesRun | null>(null)
  /** Dernière lecture demandée. */
  reads = 0

  readonly tags = $derived([...new Set((this.items ?? []).flatMap((item) => item.tags))].sort((a, b) => a.localeCompare(b)))
  readonly sorted = $derived(inOrder(this.items ?? [], this.order))
  /** Celles que garde le filtre. */
  readonly shown = $derived(this.sorted.filter((item) => isKept(item, this.filter)))
  readonly chosen = $derived(this.shown.filter(({ path }) => !this.off.has(path)))
  /** Champs dont le nombre ne convient pas. Les itérations ne comptent pas quand les données les donnent. */
  readonly faulty = $derived(NUMBERS.filter((name) => wholeOf(name, this.numbers[name]) === null && !(name === 'iterations' && this.data)))

  get isRunning() {
    return this.run?.isRunning ?? false
  }

  check(items: Array<SeriesItem>, isOn: boolean) {
    for (const { path } of items) {
      if (isOn) this.off.delete(path)
      else this.off.add(path)
    }
  }

  move(path: RelPath, target: RelPath, side: 'before' | 'after') {
    const tree = (this.items ?? []).map((item) => item.path)
    const order = placed(this.sorted.map((item) => item.path), path, target, side)
    this.order = order.every((other, i) => other === tree[i]) ? null : order
  }

  /** Une étiquette ne peut pas être à la fois voulue et écartée. */
  toggleTag(tag: string, list: 'tags' | 'without') {
    const other = list === 'tags' ? 'without' : 'tags'
    const has = this.filter[list].includes(tag)
    this.filter[list] = has ? this.filter[list].filter((one) => one !== tag) : [...this.filter[list], tag]
    this.filter[other] = this.filter[other].filter((one) => one !== tag)
  }

  relocate(from: RelPath, to: RelPath) {
    this.order = this.order?.map((path) => relocated(path, from, to)) ?? null
    for (const path of [...this.off]) {
      const next = relocated(path, from, to)
      if (next !== path && this.off.delete(path)) this.off.add(next)
    }
  }
}

export class Series {
  #byDocument = new SvelteMap<DocId, DocumentSeries>()

  of(doc: DocId): DocumentSeries {
    return this.#byDocument.get(doc) ?? EMPTY
  }
  /** Pour y écrire. Jamais pendant qu'un composant se dessine. */
  open(doc: DocId): DocumentSeries {
    let series = this.#byDocument.get(doc)
    if (!series) this.#byDocument.set(doc, (series = new DocumentSeries()))
    return series
  }

  #running(send: SendId) {
    return [...this.#byDocument.values()].find(({ run }) => run?.send === send)?.run
  }
  /** Une série oubliée, ou remplacée depuis, n'a plus d'écran. */
  receive(send: SendId, entry: SeriesEntry) {
    this.#running(send)?.receive(entry)
  }
  progress(send: SendId, phase: Phase) {
    this.#running(send)?.progress(phase)
  }

  /** Rend l'identifiant que Rust doit arrêter. */
  cancel(doc: DocId): SendId | null {
    const { run } = this.of(doc)
    if (!run?.isRunning || run.isStopping) return null
    run.isStopping = true
    return run.send
  }

  forget(doc: DocId) {
    this.#byDocument.delete(doc)
  }

  /** Requête ou dossier renommé ou déplacé : son rang et sa case suivent. */
  relocate(docs: Array<DocId>, from: RelPath, to: RelPath) {
    for (const doc of docs) this.#byDocument.get(doc)?.relocate(from, to)
  }
}

const EMPTY = new DocumentSeries()

/** Noms des dossiers qui mènent à une requête, à partir de ce document. Vide : elle est à sa racine. */
export function foldersOf(ws: Workspace, doc: OpenDocument): (path: RelPath) => string {
  const names = new Map((ws.trees.get(doc.collection ?? '') ?? []).filter(({ kind }) => kind === 'folder').map(({ path, name }) => [path, name]))
  const own = doc.path ? doc.path.split('/').length : 0
  return (path) => {
    const parts = path.split('/').slice(0, -1)
    return parts.slice(own).map((part, i) => names.get(parts.slice(0, own + i + 1).join('/')) ?? part).join(' / ')
  }
}

// ---- Gestes

/** Relit ce qu'il y a à jouer, frappes en cours comprises. */
export async function readItems(ws: Workspace, doc: OpenDocument) {
  const series = ws.series.open(doc.id)
  const read = ++series.reads
  // Un brouillon refusé est déjà signalé : la liste se lit quand même.
  await ws.documents.flushAll().catch(() => {})
  try {
    const content = await ws.api.seriesItems({ doc: doc.id })
    if (read !== series.reads) return
    Object.assign(series, { ...content, unread: null })
    // Une étiquette que plus rien ne porte viderait la liste sans qu'aucun bouton ne le montre.
    for (const list of ['tags', 'without'] as const) series.filter[list] = series.filter[list].filter((tag) => series.tags.includes(tag))
  } catch (reason) {
    if (read === series.reads) series.unread = failureOf(reason)
  }
}

export async function pickData(ws: Workspace, doc: OpenDocument) {
  const series = ws.series.open(doc.id)
  try {
    const data = await ws.api.seriesDataPick({ doc: doc.id })
    series.dataFailure = null
    if (!data) return
    series.data = data
    ws.dialogs.announce(`${data.name}, ${plural('ui.count.rows', data.rows)}`)
  } catch (reason) {
    series.dataFailure = failureOf(reason)
    ws.dialogs.announce(failureText(series.dataFailure))
  }
}

export async function forgetData(ws: Workspace, doc: OpenDocument) {
  await ws.attempt(ws.api.seriesDataForget({ doc: doc.id }))
  Object.assign(ws.series.open(doc.id), { data: null, dataFailure: null })
}

/** Le bouton dit où partent les requêtes dès que l'environnement est protégé. */
export function seriesLabel(ws: Workspace): string {
  if (!ws.environment?.protected) return t('ui.series.start')
  return ws.look.icon === 'production' ? t('ui.series.start_production') : t('ui.series.start_on', { environment: ws.environmentName })
}

/** Ce qui est en vol finit de s'arrêter : un second appui ne ferait rien de plus. */
export const stopLabel = (run: SeriesRun) => t(run.isStopping ? 'ui.series.stopping' : 'ui.series.stop')

/** Ctrl+Entrée sur un dossier ou une collection : mène au volet qui dit ce qui jouera, puis le joue. */
export async function launch(ws: Workspace, doc: OpenDocument) {
  if (isFormless(doc)) return ws.say('ui.series.as_text')
  return ws.requestTab === 'run' ? startSeries(ws, doc) : showPanel(ws)
}

/** Le focus attend sur le bouton : Entrée lance. */
async function showPanel(ws: Workspace) {
  ws.requestTab = 'run'
  await tick()
  document.getElementById('series-start')?.focus()
}

/** « Exécuter… », dans le menu de l'arbre. */
export async function prepareSeries(ws: Workspace, collection: CollectionId, path: RelPath) {
  const doc = await ws.open(collection, path, false)
  if (doc) await (isFormless(doc) ? ws.say('ui.series.as_text') : showPanel(ws))
}

/** Ouvert en texte, ce document n'a pas de volets. */
const isFormless = (doc: OpenDocument) => doc.content.type !== 'value' || doc.misshapen

export async function startSeries(ws: Workspace, doc: OpenDocument) {
  const series = ws.series.open(doc.id)
  const [faulty] = series.faulty
  if (faulty) return refuseNumber(ws, series, faulty)
  // Elle joue les brouillons de tous les documents : aucun secret ne doit rester dans son champ.
  const lost = await ws.settle()
  if (!lost) return
  if (!series.items) await readItems(ws, doc)
  // Une à la fois, même si deux gestes ont attendu ensemble la lecture de la liste ; et l'onglet a pu se fermer pendant ce temps.
  if (series.isRunning || ws.series.of(doc.id) !== series) return
  if (!series.chosen.length) return ws.dialogs.say(t('ui.series.nothing_chosen'), lost)
  const { numbers, data, bail, failOnStatus } = series
  const order: SeriesOrder = {
    items: series.chosen.map(({ path }) => path),
    iterations: data ? 1 : wholeOf('iterations', numbers.iterations)!,
    data: data !== null,
    delay: wholeOf('delay', numbers.delay)!,
    lanes: wholeOf('lanes', numbers.lanes)!,
    bail,
    failOnStatus,
    scripts: ws.playsScripts(doc),
  }
  const environment = ws.environmentOf(doc)
  const run = new SeriesRun(order, environment, data?.rows ?? 1)
  series.run = run
  ws.dialogs.announce(plural('ui.series.started', run.total))
  try {
    await ws.documents.flushAll()
    run.finish(await ws.api.seriesStart({ doc: doc.id, environment: environment?.path ?? null, send: run.send, order }))
  } catch (reason) {
    run.fail(failureOf(reason))
  }
  if (ws.series.of(doc.id).run === run) ws.dialogs.announce([verdict(run), ...tally(run.counts)].join(', '))
}

async function refuseNumber(ws: Workspace, series: DocumentSeries, name: SeriesNumber) {
  series.isOpen = true
  ws.dialogs.fail(limitText(name))
  await tick()
  document.getElementById(`series-${name}`)?.focus()
}

export function limitText(name: SeriesNumber): string {
  const { min, max } = SERIES_LIMITS[name]
  return t('ui.series.limits', { name: t(`ui.series.${name}`), min: number(min), max: number(max) })
}

/** Ce qu'il faut retenir du bilan, en deux mots. */
export function verdict({ summary, failure, isCancelled }: SeriesRun): string {
  if (isCancelled) return t('ui.series.cancelled')
  if (failure) return t('ui.series.unplayed')
  return t(summary?.success ? 'ui.series.success' : 'ui.series.failure')
}

const TALLY = [['passed', 'ui.series.passed'], ['failed', 'ui.series.failed'], ['skipped', 'ui.series.skipped'], ['notRun', 'ui.series.notRun']] as const
/** « 7 réussies, 2 en échec » : ce qui vaut zéro ne se dit pas, sauf s'il n'y a rien d'autre. */
export function tally(counts: SeriesCounts): Array<string> {
  const told = TALLY.filter(([outcome]) => counts[outcome])
  return (told.length ? told : TALLY.slice(0, 1)).map(([outcome, key]) => plural(key, counts[outcome]))
}

/** Pourquoi cette ligne se remarque : son premier test en échec, ce qui a empêché l'envoi, ou son statut. Vide : rien à en dire. */
export function reasonOf(entry: SeriesEntry): string {
  const status = String(entry.status ?? '')
  if (isUnchecked(entry)) return t('ui.series.status_unchecked', { status })
  if (entry.outcome !== 'failed') return ''
  const broken = entry.checks.find(({ failure }) => failure !== null)
  if (broken) return t('ui.series.reason', { name: broken.name, failure: broken.failure!.split('\n')[0]! })
  // D'un script, la suite dit son niveau et ses lignes : le détail les montre.
  return entry.error?.split('\n')[0] ?? t('ui.series.status_failed', { status })
}

/** Réponse d'une ligne du bilan. Sans réponse, son détail dit quand même pourquoi. */
export async function viewEntry(ws: Workspace, doc: OpenDocument, run: SeriesRun, entry: SeriesEntry) {
  run.active = entry
  run.viewed = { entry, exchange: entry.kept ? undefined : null }
  if (entry.checks.some(({ failure }) => failure !== null)) ws.responseTab = 'checks'
  if (!entry.kept) return
  const exchange = await ws.attempt(ws.api.seriesExchange({ doc: doc.id, rank: entry.rank }))
  if (run.viewed?.entry === entry) run.viewed = { entry, exchange }
}

/** Le focus revient sur la ligne que l'on lisait. */
export async function leaveEntry(run: SeriesRun) {
  run.viewed = null
  await tick()
  document.getElementById('series-entries')?.focus()
}

/** Format et contenu en une question ; l'emplacement, au système. */
export async function saveReport(ws: Workspace, doc: OpenDocument) {
  const answer = await ws.dialogs.askMore({
    title: t('ui.series.report_title'),
    text: t('ui.series.report_text'),
    option: t('ui.series.report_details'),
    choices: [cancelChoice(), { id: 'json', label: t('ui.series.report_json') }, { id: 'junit', label: t('ui.series.report_junit') }, { id: 'html', label: t('ui.series.report_html'), style: 'strong' }],
    initial: 'html',
  })
  if (!answer || answer.choice === 'cancel') return
  const isSaved = await ws.attempt(ws.api.seriesReport({ doc: doc.id, format: answer.choice as ReportFormat, details: answer.isChecked }))
  if (isSaved) ws.say('ui.series.report_saved')
}
