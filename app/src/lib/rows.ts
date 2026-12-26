// Lecture d'une réponse découpée en rangées par Rust. Petite, elle est chargée en entier ; grande, CodeMirror ne
// contient que les rangées voisines de la zone visible (montage « c » des essais de la phase 0). Le curseur et la
// sélection se tiennent donc ici, en rangées de la vue entière : l'éditeur n'en montre que la partie chargée.

import { defaultKeymap } from '@codemirror/commands'
import { Annotation, type ChangeSpec, Compartment, EditorState, type Extension, Prec } from '@codemirror/state'
import { EditorView, highlightActiveLine, keymap, lineNumbers } from '@codemirror/view'
import type { Api, Match, ResponseView, Row, RowPlace } from './api'
import { copyWith } from './clipboard'
import { common, jsonLines, LINE_HEIGHT } from './editor'
import { foldGutter, rowMarks } from './rows-marks'
import { cursorKeys, ROW_END } from './rows-keys'

/** Rangées chargées avant et après la zone visible : chaque portion se dessine d'un trait, 40 bloquaient WebKitGTK 65 ms. */
const MARGIN = 20
/** WebKit et Chromium plafonnent la hauteur d'un élément vers 33,5 millions de pixels. */
const MAX_HEIGHT = 15_000_000
/** Marge en haut, comme dans l'éditeur de la requête. */
const TOP = 6
const BOTTOM = 40
/** Marge de gauche : place des numéros au moins, leur retrait, les plis. */
const NUMBERS = 42
const INDENT = 14
const FOLDS = 24
/** Sa largeur, au plus, dans une vue de tant de rangées dont un chiffre prend tant de pixels. */
export const gutterWidth = (rows: number, digit: number) => Math.max(NUMBERS, String(rows).length * digit + INDENT) + FOLDS

/** Sélection posée par nous, et non par l'utilisateur. */
const ours = Annotation.define<true>()

/** Où l'on en était dans une vue. */
export type Reading = { rows: number; scrollTop: number; anchor: RowPlace; head: RowPlace }

export type RowsOptions = {
  host: HTMLElement
  source: Pick<Api, 'responseRows' | 'responseFold' | 'responseCopy'>
  view: ResponseView
  isColored: boolean
  /** Sans numéros : JSON brut, replié dans le volet comme dans la maquette. */
  hasNumbers: boolean
  label: string
  start: Reading | null
  onFailure: (reason: unknown) => void
  /** Passage replié (nombre de lignes cachées) ou rouvert (0). */
  onFold: (lines: number) => void
}

export class RowsViewer {
  readonly scroller: HTMLElement
  readonly #view: EditorView
  readonly #options: RowsOptions
  readonly #info: ResponseView
  readonly #spacer = document.createElement('div')
  readonly #holder = document.createElement('div')
  readonly #marks = new Compartment()
  #total: number
  #from = 0
  #rows: Array<Row> = []
  #anchor: RowPlace = { row: 0, start: 0 }
  #head: RowPlace = { row: 0, start: 0 }
  #match: Match | null = null
  #loading: Promise<void> | null = null
  #isDestroyed = false
  /** Retenu en défilant : à la fermeture, le volet a déjà quitté la page et ne le dit plus. */
  #scrollTop = 0

  constructor(options: RowsOptions) {
    const { host, view: info, start } = options
    this.#options = options
    this.#info = info
    this.#total = start?.rows ?? info.rows
    if (!info.whole) {
      this.#holder.className = 'rows-holder'
      this.scroller = document.createElement('div')
      this.scroller.className = 'rows-scroller'
      this.scroller.append(this.#spacer, this.#holder)
      host.append(this.scroller)
    }
    this.#view = new EditorView({ parent: info.whole ? host : this.#holder, state: EditorState.create({ extensions: this.#extensions() }) })
    this.scroller ??= this.#view.scrollDOM
    this.scroller.addEventListener('scroll', () => this.#onScroll(), { passive: true })
    void this.#open(start)
  }

  async #open(start: Reading | null) {
    if (start) {
      this.#anchor = start.anchor
      this.#head = start.head
      this.#spacer.style.height = `${this.#height}px`
      if (!this.#info.whole) this.scroller.scrollTop = start.scrollTop
    }
    await this.#load()
    // Une fois la hauteur mesurée : avant, le volet est encore trop court pour défiler jusque-là.
    if (start && this.#info.whole) this.#view.requestMeasure({ read: () => {}, write: () => void (this.scroller.scrollTop = start.scrollTop) })
  }

  #extensions(): Extension {
    const { isColored, hasNumbers, label } = this.#options
    const { whole, format } = this.#info
    const digits = String(this.#total).length
    return [
      common(label),
      EditorState.readOnly.of(true),
      hasNumbers ? lineNumbers({ formatNumber: (n) => String(this.#rows[n - 1]?.line || (n > this.#rows.length ? '' : '·')) }) : [],
      format === 'pretty' ? foldGutter((index) => this.#rows[index]?.fold ?? null, (index) => void this.#fold(index)) : [],
      whole && !hasNumbers ? EditorView.lineWrapping : [],
      isColored ? jsonLines : [],
      highlightActiveLine(),
      this.#marks.of([]),
      whole ? [] : Prec.high(cursorKeys(this)),
      keymap.of([{ key: 'Enter', run: () => this.#foldAtCursor() }, { key: 'Space', run: () => this.#foldAtCursor() }, ...defaultKeymap.filter((binding) => binding.key !== 'Mod-Enter')]),
      copyWith.of(() => this.#copy()),
      EditorView.updateListener.of((update) => {
        if (update.selectionSet && !update.transactions.some((transaction) => transaction.annotation(ours))) this.#follow()
      }),
      EditorView.contentAttributes.of({ 'aria-readonly': 'true' }),
      // Avant les réglages communs, sinon ils l'emportent.
      Prec.high(EditorView.theme({
        ...(whole && !hasNumbers ? { '.cm-content': { padding: '8px 14px 40px' }, '.cm-line': { padding: '0' } } : { '.cm-line': { height: `${LINE_HEIGHT}px` } }),
        // Sans plis, rien ne sépare les numéros du texte.
        '.cm-gutters': { paddingRight: format === 'pretty' ? '0' : '12px' },
        '.cm-lineNumbers .cm-gutterElement': { padding: '0', minWidth: `max(${NUMBERS}px, calc(${digits}ch + ${INDENT}px))` },
        '.cm-fold-gutter': { width: `${FOLDS}px` },
        ...(whole ? {} : { '&': { height: 'auto' }, '.cm-content': { padding: hasNumbers ? '0' : '0 14px' }, '.cm-scroller': { overflow: 'visible' } }),
      })),
    ]
  }

  // ---- Curseur et sélection

  get head(): RowPlace {
    return this.#head
  }
  get lastRow(): number {
    return this.#total - 1
  }
  /** Rangées d'un écran, moins une pour garder un repère. */
  get page(): number {
    return Math.max(1, Math.floor(this.scroller.clientHeight / LINE_HEIGHT) - 1)
  }

  /** L'utilisateur a bougé le curseur dans la portion chargée. */
  #follow() {
    const { anchor, head } = this.#view.state.selection.main
    this.#head = this.#placeAt(head)
    // Une ancre restée au bord de la portion est en fait plus loin : l'étendre ne la rapproche pas.
    if (anchor === head || anchor !== this.#offsetIn(this.#anchor)) this.#anchor = this.#placeAt(anchor)
  }
  #placeAt(position: number): RowPlace {
    const line = this.#view.state.doc.lineAt(position)
    return { row: this.#from + line.number - 1, start: position - line.from }
  }
  /** Position dans l'éditeur, au bord si la rangée n'est pas chargée. */
  #offsetIn({ row, start }: RowPlace): number {
    const { doc } = this.#view.state
    const index = row - this.#from
    if (index < 0) return 0
    if (index >= doc.lines) return doc.length
    const line = doc.line(index + 1)
    return Math.min(line.to, line.from + start)
  }
  #selection = () => ({ selection: { anchor: this.#offsetIn(this.#anchor), head: this.#offsetIn(this.#head) }, annotations: ours.of(true) })

  /** Va à une rangée de la vue entière, chargée ou non. */
  goTo(place: RowPlace, isExtending: boolean) {
    this.#head = { row: Math.min(this.lastRow, Math.max(0, place.row)), start: place.start }
    if (!isExtending) this.#anchor = this.#head
    this.#view.dispatch(this.#selection())
    void this.reveal()
  }
  selectAll() {
    this.#anchor = { row: 0, start: 0 }
    this.#head = { row: this.lastRow, start: ROW_END }
    this.#view.dispatch(this.#selection())
  }
  scrollBy(rows: number) {
    this.scroller.scrollTop = this.#offsetOf(Math.max(0, this.#firstRow() + rows))
  }
  /** Amène la rangée du curseur à l'écran et dans la portion chargée. */
  async reveal() {
    const { row } = this.#head
    const visible = this.scroller.clientHeight / LINE_HEIGHT
    const first = this.#firstRow()
    if (row < first) this.scroller.scrollTop = row === 0 ? 0 : this.#offsetOf(row)
    else if (row > first + visible - 2) this.scroller.scrollTop = this.#offsetOf(row - visible + 2)
    await this.#load()
  }
  get isCursorLoaded(): boolean {
    const { row } = this.#head
    return (row > this.#from || row === 0) && (row < this.#from + this.#rows.length - 1 || row === this.lastRow)
  }

  /** Rust joint les rangées d'une même ligne, et connaît celles qui ne sont pas chargées. */
  #copy() {
    const isAfter = this.#head.row > this.#anchor.row || (this.#head.row === this.#anchor.row && this.#head.start > this.#anchor.start)
    const [from, to] = isAfter ? [this.#anchor, this.#head] : [this.#head, this.#anchor]
    if (from.row === to.row && from.start === to.start) return
    this.#options.source.responseCopy({ view: this.#info.id, range: { from, to } }).catch(this.#options.onFailure)
  }

  // ---- Plis et recherche

  #foldAtCursor(): boolean {
    void this.#fold(this.#view.state.doc.lineAt(this.#view.state.selection.main.head).number - 1)
    return true
  }

  async #fold(index: number) {
    const row = this.#from + index
    if (!this.#rows[index]?.fold) return
    try {
      const total = await this.#options.source.responseFold({ view: this.#info.id, row })
      const moved = total - this.#total
      const follow = (place: RowPlace): RowPlace => (place.row > row ? { ...place, row: Math.max(row, place.row + moved) } : place)
      this.#total = total
      this.#anchor = follow(this.#anchor)
      this.#head = follow(this.#head)
      this.#match = null
      await this.#load(true)
      const { fold } = this.#rows[row - this.#from] ?? {}
      this.#options.onFold(fold?.type === 'closed' ? fold.lines : 0)
    } catch (reason) {
      this.#options.onFailure(reason)
    }
  }

  /** Montre un résultat de recherche. Le passage a pu être déplié par Rust. */
  async show(match: Match | null) {
    this.#match = match
    if (!match) return this.#mark()
    const isUnfolded = match.rows !== this.#total
    this.#total = match.rows
    // Un dépliage encore en route, demandé par la lettre d'avant : la hauteur du volet n'est pas encore la bonne.
    await (isUnfolded ? this.#load(true) : this.#loading)
    // Une lettre de plus, entre-temps : c'est son résultat qui compte.
    if (this.#match !== match) return
    if (this.#info.whole) {
      const position = this.#offsetIn(match)
      this.#view.dispatch({ effects: EditorView.scrollIntoView(position, { y: 'nearest', yMargin: 3 * LINE_HEIGHT }) })
    } else {
      // En rangées : proportionnel, un pixel de défilement en vaut plusieurs.
      const [first, visible] = [this.#firstRow(), this.scroller.clientHeight / LINE_HEIGHT]
      if (match.row < first + 1 || match.row > first + visible - 2) this.scroller.scrollTop = this.#offsetOf(Math.max(0, match.row - visible / 2))
      this.scroller.scrollLeft = 0
    }
    await this.#load()
    this.#mark()
    // Au bout d'une longue ligne, il faut aussi défiler de côté. Pas `scrollIntoView` : de haut en bas, un pixel de trop
    // déplacerait de cent rangées.
    if (!this.#info.whole) this.#view.requestMeasure({ read: () => this.#hidden(), write: (hidden) => hidden > 0 && (this.scroller.scrollLeft += hidden + LINE_HEIGHT) })
  }

  /** Pixels du résultat courant au-delà du bord droit. */
  #hidden(): number {
    const found = this.#holder.querySelector('.cm-searchMatch')?.getBoundingClientRect()
    return found ? found.right - this.scroller.getBoundingClientRect().left - this.scroller.clientWidth : 0
  }

  /** Rend de quoi reprendre au même endroit. */
  destroy(): Reading {
    this.#isDestroyed = true
    const reading = { rows: this.#total, scrollTop: this.#scrollTop, anchor: this.#anchor, head: this.#head }
    this.#view.destroy()
    if (!this.#info.whole) this.scroller.remove()
    return reading
  }

  // ---- Position. Au-delà de MAX_HEIGHT, le défilement devient proportionnel.

  get #height() {
    return Math.min(this.#total * LINE_HEIGHT + TOP + BOTTOM, MAX_HEIGHT)
  }
  get #isProportional() {
    return !this.#info.whole && this.#height === MAX_HEIGHT
  }
  #firstRow(): number {
    const { scrollTop, clientHeight } = this.scroller
    if (!this.#isProportional) return Math.max(0, scrollTop - TOP) / LINE_HEIGHT
    return (scrollTop / (this.#height - clientHeight)) * (this.#total - clientHeight / LINE_HEIGHT)
  }
  #offsetOf(row: number): number {
    if (!this.#isProportional) return TOP + row * LINE_HEIGHT
    return (row / (this.#total - this.scroller.clientHeight / LINE_HEIGHT)) * (this.#height - this.scroller.clientHeight)
  }

  /**
   * Cale la portion chargée sur la position courante. Si la bonne n'est pas encore arrivée, la dernière reçue reste
   * affichée, avec ses vrais numéros de ligne : jamais de zone vide pendant un défilement rapide.
   */
  #place() {
    if (this.#info.whole) return
    const visible = this.scroller.clientHeight / LINE_HEIGHT
    const last = Math.max(0, this.#rows.length - visible)
    const offset = Math.min(last, Math.max(0, this.#firstRow() - this.#from))
    const pad = Math.max(0, TOP - this.scroller.scrollTop)
    this.#holder.style.transform = `translateY(${this.scroller.scrollTop - offset * LINE_HEIGHT + pad}px)`
  }

  // ---- Chargement

  #isCovered(): boolean {
    if (this.#info.whole) return this.#rows.length >= this.#total
    const first = Math.floor(this.#firstRow())
    const last = Math.min(this.#total, first + Math.ceil(this.scroller.clientHeight / LINE_HEIGHT) + 1)
    return this.#rows.length > 0 && first >= this.#from && last <= this.#from + this.#rows.length
  }

  #onScroll() {
    this.#scrollTop = this.scroller.scrollTop
    this.#place()
    if (!this.#isCovered()) void this.#load()
  }

  /** Une seule demande à la fois : pendant un défilement rapide, seule la dernière position compte. */
  async #load(isStale = false): Promise<void> {
    if (this.#loading) {
      await this.#loading
      return this.#load(isStale)
    }
    if (!isStale && this.#isCovered()) return
    this.#loading = this.#read(isStale)
      .catch(this.#options.onFailure)
      .finally(() => (this.#loading = null))
    return this.#loading
  }

  async #read(isStale: boolean) {
    for (let isOver = false; !isOver; ) {
      const visible = Math.ceil(this.scroller.clientHeight / LINE_HEIGHT)
      const from = this.#info.whole ? 0 : Math.max(0, Math.floor(this.#firstRow()) - MARGIN)
      const wanted = Math.min(this.#info.whole ? this.#total : visible + 2 * MARGIN, this.#total - from)
      const rows = await this.#rowsFrom(from, wanted)
      if (this.#isDestroyed) return
      const changes = this.#changesTo(from, rows, isStale)
      this.#from = from
      this.#rows = rows
      this.#spacer.style.height = `${this.#height}px`
      // Tout ce qui se lit de la page, avant de changer le texte : après, elle se remettrait en forme rien que pour le dire.
      this.#place()
      // Moins de rangées qu'annoncé : redemander n'en donnerait pas plus.
      isOver = rows.length < wanted || this.#isCovered()
      const { scrollTop } = this.scroller
      this.#view.dispatch({ changes, annotations: ours.of(true) })
      this.#view.dispatch(this.#selection())
      this.#mark()
      // Replier remplace tout le texte : garder la position.
      if (this.#info.whole) this.scroller.scrollTop = scrollTop
    }
  }

  /**
   * De la portion chargée à la suivante. Ce qui reste n'est pas touché : une sélection à la souris, étendue pendant que la suite
   * arrive, garde son départ.
   */
  #changesTo(from: number, rows: Array<Row>, isStale: boolean): ChangeSpec {
    const { doc } = this.#view.state
    const text = (part: Array<Row>) => part.map((row) => row.text).join('\n')
    const [oldFrom, oldTo, to] = [this.#from, this.#from + this.#rows.length, from + rows.length]
    const isApart = isStale || !this.#rows.length || Math.min(to, oldTo) <= Math.max(from, oldFrom)
    const before = from < oldFrom ? { from: 0, insert: `${text(rows.slice(0, oldFrom - from))}\n` } : { from: 0, to: isApart ? 0 : doc.line(from - oldFrom + 1).from }
    const after = to > oldTo ? { from: doc.length, insert: `\n${text(rows.slice(oldTo - from))}` } : { from: isApart ? 0 : doc.line(to - oldFrom).to, to: doc.length }
    return isApart ? { from: 0, to: doc.length, insert: text(rows) } : [before, after]
  }

  /** Rust borne la taille de chaque réponse : redemander la suite. */
  async #rowsFrom(from: number, count: number): Promise<Array<Row>> {
    const rows: Array<Row> = []
    while (rows.length < count) {
      const next = await this.#options.source.responseRows({ view: this.#info.id, from: from + rows.length, count: count - rows.length })
      if (!next.length) break
      rows.push(...next)
    }
    return rows
  }

  /** Passages repliés et résultat courant de la recherche. */
  #mark() {
    const decorations = rowMarks(this.#view.state.doc, this.#rows, this.#match && { ...this.#match, row: this.#match.row - this.#from })
    this.#view.dispatch({ effects: this.#marks.reconfigure(EditorView.decorations.of(decorations)) })
  }
}
