// Exécution en série du faux cœur : les requêtes partent vraiment vers le faux serveur, dans l'ordre que décide `runner.ts`.
//   scenario=series   étiquettes, vérifications, sauts et échecs (series-data.ts) ; count=<n> : à la place, n requêtes toutes simples
//   data=<nom>        fichier que rend le dialogue : `clients` (d'office), `large` (10 000 lignes), `wide` (40 colonnes), `broken`,
//                     `none` (l'utilisateur renonce)
//   kept=<n>          seules les n premières réponses se relisent
//   refuse=1          l'utilisateur refuse d'écrire dans un environnement protégé
// shortcut: aucun moteur de scripts. `bru.runner.skipRequest()`, `setNextRequest('…')`, `setNextRequest(null)` et `stopExecution()` se
// reconnaissent à leur texte, sans condition ; les vérifications, elles, se jouent sur la réponse. Le reste se prouve avec le vrai cœur.

import type { Commands, ParentFile, RequestFile } from '../index'
import { failureText } from '../../i18n.svelte'
import type { Check, DocId, Exchange, Failure, RelPath, SendId, SeriesContent, SeriesEntry, SeriesItem, SeriesOrder } from '../types'
import type { Core } from './core'
import { type Item, kindOf } from './data'
import { nameOf, type Open } from './documents'
import { chainOf, scopesOf } from './lineage'
import { bodyText, preview } from './preview'
import { Scopes } from './render'
import { answered, factsOf, HAS_HOST, NO_HOST, SAFE } from './requests'
import { type Flow, type Played, runSeries } from './runner'
import { DATA, type DataRow } from './series-data'
import { answer } from './server'
import { failure } from './text'

type Script = { type?: string; code?: string; disabled?: boolean }
type Assertion = { expression?: string; operator?: string; value?: string; disabled?: boolean }
/** Dernière série d'un document : ce que `seriesExchange` et `seriesReport` en relisent. */
type Past = { exchanges: Map<number, Exchange>; entries: Array<SeriesEntry> }

const rowsOf = <Row extends { disabled?: boolean }>(list: unknown) => (Array.isArray(list) ? (list as Array<Row>) : []).filter((row) => row.disabled !== true)
const tagsOf = (file: Record<string, unknown>) => ((file as ParentFile).info?.tags ?? []).map(String)
/** Quelque chose n'y joue qu'avec l'accord des scripts. */
const isScripted = ({ runtime, request }: Record<string, unknown>) =>
  [runtime, request].some((part) => (['scripts', 'assertions', 'actions'] as const).some((key) => rowsOf((part as Record<string, unknown> | undefined)?.[key]).length > 0))

// ---- Ce qu'il y a à jouer

/** Requêtes de ce dossier et de ses sous-dossiers, dans l'ordre de l'arbre ; à part, ce qui ne s'envoie pas. */
function contentOf({ world }: Core, open: Open): SeriesContent {
  const aside: Array<RelPath> = []
  const collection = open.collection!
  const [root, faults] = [world.pathOf(open) ?? '', new Map(world.tree(collection).map((node) => [node.path, node.failure]))]
  const visit = (items: Array<Item>, parent: RelPath, above: Array<string>, isUnder: boolean): Array<SeriesItem> =>
    items.flatMap((child) => {
      const [path, file] = [parent ? `${parent}/${child.segment}` : child.segment, world.current(child)]
      const tags = [...new Set([...tagsOf(file), ...above])]
      const scripted = isUnder || isScripted(file)
      if (child.children) return visit(child.children, path, tags, scripted)
      if (kindOf(file) !== 'http') {
        aside.push(path)
        return []
      }
      const { http, runtime } = file as RequestFile
      const failure = faults.get(path) ?? null
      const tested = rowsOf(runtime?.assertions).length > 0 || rowsOf<Script>(runtime?.scripts).some(({ type, code }) => type === 'tests' || /\btest\(/.test(code ?? ''))
      return [{ path, name: nameOf(child), method: failure ? '' : String(http?.method ?? 'GET'), tags, tested, scripted, failure }]
    })
  const above = world.trail(collection, root).map((one) => world.current(one))
  return { items: visit(open.item!.children ?? [], root, above.slice(1).reverse().flatMap(tagsOf), above.some(isScripted)), aside }
}

// ---- Une requête

/** Ce que ses scripts décident de la suite, d'après leur texte. */
function directives(code: string): { flow: Flow; isSkipped: boolean } {
  const [, name] = /setNextRequest\((?:null|'([^']*)'|"([^"]*)")\)/.exec(code)?.slice(0, 3).filter((part) => part !== undefined) ?? []
  const flow: Flow = { ...(/setNextRequest\(/.test(code) && { next: name ?? null }), ...(code.includes('stopExecution()') && { stop: true }) }
  return { flow, isSkipped: code.includes('skipRequest()') }
}

const OPERATORS: Record<string, { holds: (found: string, wanted: string) => boolean; verb: string }> = {
  eq: { holds: (found, wanted) => found === wanted, verb: 'to equal' },
  neq: { holds: (found, wanted) => found !== wanted, verb: 'to not equal' },
  lt: { holds: (found, wanted) => Number(found) < Number(wanted), verb: 'to be below' },
  contains: { holds: (found, wanted) => found.includes(wanted), verb: 'to include' },
}
/** Vérification jouée sur la réponse : `res.status`, `res.body.<champ>`. */
function checked({ expression = '', operator = 'eq', value = '' }: Assertion, { status, body }: { status: number; body: string }): Check {
  const read = (path: string) => path.split('.').reduce((found: unknown, key) => (found as Record<string, unknown> | null)?.[key], { status, body: body.startsWith('{') ? JSON.parse(body) : body })
  const found = String(read(expression.replace(/^res\./, '')))
  const { holds, verb } = OPERATORS[operator]!
  return { name: `${expression} ${operator} ${value}`, failure: holds(found, value) ? null : `AssertionError: expected ${found} ${verb} ${value}` }
}

/** Joue les requêtes d'une série. Rien n'en reste ailleurs : ni cookie, ni variable. */
class Player {
  /** Valeurs `{{?…}}` : demandées une fois pour toute la série. */
  #answers = new Map<string, Promise<string>>()
  #yielded = performance.now()

  constructor(readonly core: Core, readonly doc: Open, readonly send: SendId, readonly order: SeriesOrder, readonly rows: Array<DataRow>) {}

  /** Document déjà ouvert, brouillon compris ; sinon un autre, que le faux cœur ne retient pas. */
  #openOf(path: RelPath): Open {
    const { world } = this.core
    const collection = this.doc.collection!
    const item = world.find(collection, path)
    const shown = [...world.open.values()].find((open) => open.item === item)
    return shown ?? { id: '', collection, item, kind: 'request', draft: null, lines: null, asText: false, name: nameOf(item), revision: 0, base: 0, source: {}, unchecked: new Set() }
  }

  /** À neuf : sans les variables des envois faits à la main, avec la ligne de données par-dessus tout. */
  #scopes(open: Open, iteration: number): Scopes {
    const variables = Object.entries(this.rows[iteration] ?? {}).map(([name, value]) => ({ name, value }))
    const others = scopesOf(this.core.world, open).scopes.filter(({ origin }) => origin.level !== 'session')
    return new Scopes([{ origin: { level: 'session', name: '', path: null }, variables, secret: () => undefined }, ...others])
  }

  /** Ce que cette requête enverrait. */
  sent(path: RelPath, iteration: number, answers: Array<[string, string]> = []) {
    const open = this.#openOf(path)
    const [chain, scopes] = [chainOf(this.core.world, open), this.#scopes(open, iteration)]
    scopes.answers = new Map(answers)
    const sent = preview(chain, scopes, factsOf(this.core, open))
    return { ...sent, open, body: () => scopes.render(bodyText(chain.request)) }
  }

  /** Rejette si l'utilisateur renonce. */
  #ask(names: Array<string>, path: RelPath): Promise<Array<[string, string]>> {
    const { asked, world } = this.core
    const fresh = names.filter((name) => !this.#answers.has(name))
    if (fresh.length) {
      const values = new Promise<Array<string> | null>((answer) => asked.set(this.send, answer))
      for (const [i, name] of fresh.entries()) this.#answers.set(name, values.then((given) => given?.[i] ?? Promise.reject(failure('ui.cancelled'))))
      world.emit({ type: 'sendQuestion', send: this.send, request: path.replace(/\.yml$/, ''), names: fresh })
    }
    return Promise.all(names.map(async (name): Promise<[string, string]> => [name, await this.#answers.get(name)!]))
  }

  /** Un seul sommeil par requête. Trop court pour la minuterie du navigateur, il ne sert plus qu'à rendre la main. */
  async #wait(ms: number) {
    if (ms < 1 && performance.now() - this.#yielded < 8) return
    await new Promise((done) => setTimeout(done, ms))
    this.#yielded = performance.now()
  }

  async play({ path, method, failure: fault }: SeriesItem, iteration: number): Promise<Played> {
    const { core, order } = this
    const { request, parents } = chainOf(core.world, this.#openOf(path))
    const scripts = [request.runtime?.scripts, ...parents.map(({ file }) => file.request?.scripts)].flatMap((list) => rowsOf<Script>(list))
    const { flow, isSkipped } = directives(order.scripts ? scripts.map(({ code }) => code ?? '').join('\n') : '')
    const blank: Played['entry'] = { outcome: 'skipped', method, address: '', status: null, duration: 0, size: 0, checks: [], journal: [], error: null, kept: false }
    if (isSkipped) return { entry: blank, flow }
    const failed = (reason: Failure, address = ''): Played => ({ entry: { ...blank, address, outcome: 'failed', error: failureText(reason) }, flow })
    if (fault) return failed(fault)
    try {
      return { ...(await this.#exchange(path, iteration, blank, rowsOf<Assertion>(request.runtime?.assertions))), flow }
    } catch (reason) {
      const refusal = reason as Refusal
      if (refusal.code === 'ui.cancelled') throw refusal
      return failed(refusal, refusal.address)
    }
  }

  async #exchange(path: RelPath, iteration: number, blank: Played['entry'], assertions: Array<Assertion>): Promise<Omit<Played, 'flow'>> {
    const { core, order } = this
    let sent = this.sent(path, iteration)
    const asked = sent.missing.map(({ name }) => name).filter((name) => name.startsWith('?'))
    if (asked.length) sent = this.sent(path, iteration, await this.#ask(asked, path))
    const { method, address, missing, open } = sent
    if (missing.length) throw failure('request.missing_variables', { names: missing.map(({ name }) => name).join(', ') })
    if (!HAS_HOST.test(address)) throw NO_HOST
    if (/^https?:\/\/[\w.-]+\.invalid\b/.test(address)) throw { ...failure('net.dns', { host: address.split('/')[2]! }), address }
    const sentAt = Date.now()
    await core.tokens.need(open, this.send, sentAt)
    const given = answer(method, address, sent.body())
    await this.#wait(given.phases.reduce((sum, ms) => sum + ms) / core.speed)
    const checks = order.scripts ? assertions.map((assertion) => checked(assertion, given)) : []
    const error = order.failOnStatus && given.status >= 400 ? failureText(failure('series.status', { status: String(given.status) })) : null
    const isFailed = error !== null || checks.some((one) => one.failure !== null)
    const { environment: active, environments } = core.world.describe(this.doc.collection!)
    const exchange = answered(core, { sent, given, environment: environments.find((other) => other.path === active) ?? null, sentAt }, { checks, journal: [], page: false })
    return { entry: { ...blank, outcome: isFailed ? 'failed' : 'passed', method, address, status: given.status, duration: exchange.timings.total, size: exchange.size, checks, error }, exchange }
  }
}
/** Échec d'une requête, avec l'adresse où elle est partie. */
type Refusal = Failure & { address?: string }

// ---- Commandes

export const seriesCommands = (core: Core) => {
  const chosen = new Map<DocId, Array<DataRow>>()
  const past = new Map<DocId, Past>()

  /** Avant que rien ne joue : rejette si le coffre est fermé ou l'environnement changé, comme un envoi. Rend le refus de l'utilisateur. */
  function refusal(player: Player, items: Array<SeriesItem>, environment: RelPath | null): Failure | null {
    const { world, options } = core
    const collection = player.doc.collection!
    if (player.order.scripts !== ((world.scripts.get(collection.id) ?? 'off') !== 'off')) throw failure('ui.doc_stale')
    if (collection.environment !== environment) throw failure('ui.environment_changed')
    const readable = items.filter((item) => !item.failure)
    if (world.vault.type !== 'ready' && readable.some(({ path }) => player.sent(path, 0).missing.some(({ secret }) => secret))) world.needVault(collection)
    const isWriting = collection.protected.has(environment ?? '') && readable.some(({ method }) => !SAFE.includes(method))
    return isWriting && options.get('refuse') ? failure('ui.environment_protected') : null
  }

  return {
    seriesItems: async ({ doc }) => contentOf(core, core.world.document(doc)),
    async seriesDataPick({ doc }) {
      const name = core.options.get('data') ?? 'clients'
      if (name === 'none') return null
      if (name === 'broken') throw failure('convert.syntax', { line: '3', column: '18', expected: 'quote' })
      const rows = DATA[name]!()
      const columns = Object.keys(rows[0]!)
      chosen.set(doc, rows)
      return { name: `${name}.csv`, rows: rows.length, columns, sample: rows.slice(0, 5).map((row) => columns.map((column) => row[column]!)) }
    },
    async seriesDataForget({ doc }) {
      chosen.delete(doc)
    },
    async seriesStart({ doc, environment, send, order }) {
      if (core.cancelled.delete(send)) throw failure('ui.cancelled')
      const open = core.world.document(doc)
      const all = new Map(contentOf(core, open).items.map((item) => [item.path, item]))
      const items = order.items.map((path) => all.get(path) ?? { path, name: path.split('/').at(-1)!.replace(/\.yml$/, ''), method: '', tags: [], tested: false, scripted: false, failure: failure('store.missing', { path }) })
      const rows = order.data ? (chosen.get(doc) ?? []) : []
      const player = new Player(core, open, send, order, rows)
      const refused = refusal(player, items, environment)
      const own: Past = { exchanges: new Map(), entries: [] }
      past.set(doc, own)
      const iterations = order.data ? rows.length : order.iterations
      if (refused) return { passed: 0, failed: 0, skipped: 0, notRun: items.length * iterations, unchecked: 0, duration: 0, success: false, stop: { type: 'refused', failure: refused } }
      core.world.emit({ type: 'sendProgress', send, phase: 'send', at: 0 })
      const limit = Number(core.options.get('kept') ?? Infinity)
      try {
        return await runSeries({
          ...order,
          items,
          iterations,
          play: (item, iteration) => player.play(item, iteration),
          tell: (entry, exchange) => {
            const kept = exchange !== undefined && own.exchanges.size < limit
            if (kept) own.exchanges.set(entry.rank, exchange)
            own.entries.push(entry)
            core.world.emit({ type: 'seriesEntry', send, entry: { ...entry, kept } })
          },
          cancelled: new Promise((cancel) => core.sending.set(send, cancel)),
        })
      } finally {
        core.sending.delete(send)
      }
    },
    seriesExchange: async ({ doc, rank }) => past.get(doc)?.exchanges.get(rank) ?? null,
    /** Le vrai rapport vient de `core::series::report` : ici, la liste des résultats, seulement pour voir un fichier partir. */
    async seriesReport({ doc, format }) {
      if (core.options.get('refuse')) return false
      const link = document.createElement('a')
      link.href = URL.createObjectURL(new Blob([JSON.stringify(past.get(doc)?.entries ?? [])]))
      link.download = { html: 'rapport.html', json: 'rapport.json', junit: 'rapport.xml' }[format]
      link.click()
      URL.revokeObjectURL(link.href)
      return true
    },
  } satisfies Partial<Commands>
}
