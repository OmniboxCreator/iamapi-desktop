// Moteur de l'exécution en série du faux cœur : les règles de `core::series` (docs/05, « Exécution en série »), sans page ni
// serveur. `play` joue une requête ; ordre, sauts, délai, itérations de front et arrêt sont ici.

import type { Exchange, Failure, SeriesEntry, SeriesItem, SeriesStop, SeriesSummary } from '../types'
import { failure } from './text'

const MAX_JUMPS = 10_000

/** `next` : chemin sans `.yml`, ou nom ; `null` finit l'itération. */
export type Flow = { next?: string | null; stop?: boolean }
export type Played = { entry: Omit<SeriesEntry, 'rank' | 'iteration' | 'path' | 'name'>; flow: Flow; exchange?: Exchange }
export type Plan = {
  items: Array<SeriesItem>
  iterations: number
  lanes: number
  delay: number
  bail: boolean
  /** Rejette si un accord manque : toute la série s'arrête. */
  play: (item: SeriesItem, iteration: number) => Promise<Played>
  tell: (entry: SeriesEntry, exchange?: Exchange) => void
  /** Tenue quand l'utilisateur renonce. */
  cancelled: Promise<void>
}

const BLANK = { address: '', status: null, duration: 0, size: 0, checks: [], journal: [], error: null, kept: false }

/** Une réponse de statut 400 ou plus que rien n'a regardée. */
const isUnchecked = ({ outcome, status, checks }: SeriesEntry) => outcome === 'passed' && (status ?? 0) >= 400 && !checks.length

export async function runSeries({ items, iterations, lanes, delay, bail, play, tell, cancelled }: Plan): Promise<SeriesSummary> {
  const startedAt = Date.now()
  const count = { passed: 0, failed: 0, skipped: 0, notRun: 0 }
  let [stop, rank, unchecked, started]: [SeriesStop | null, number, number, number] = [null, 0, 0, 0]
  let halt = () => {}
  /** Tenue au premier arrêt, quel qu'il soit : plus rien ne commence. */
  const halted = new Promise<void>((done) => (halt = done))
  const end = (reason: SeriesStop) => {
    // Un arrêt demandé par un script ne tait ni une étape introuvable, ni l'utilisateur qui renonce.
    if (stop === null || (stop.type === 'script' && reason.type !== 'bail') || (stop.type === 'bail' && reason.type === 'cancelled')) stop = reason
    halt()
  }
  /** Seul celui de l'utilisateur abandonne ce qui est en vol ; un autre laisse finir les requêtes des autres files. */
  const abandoned = cancelled.then(() => {
    end({ type: 'cancelled' })
    return 'halted' as const
  })

  const told = (item: SeriesItem, iteration: number, { entry, exchange }: Omit<Played, 'flow'>) => {
    const { path, name } = item
    const whole: SeriesEntry = { rank: rank++, iteration, path, name, ...entry }
    count[whole.outcome]++
    if (isUnchecked(whole)) unchecked++
    tell(whole, exchange)
  }

  /** Rang de l'étape demandée : par son chemin, sinon par son nom, la première après `at` d'abord. */
  function find(wanted: string, at: number): number {
    const exact = items.findIndex(({ path }) => path === `${wanted}.yml`)
    if (exact >= 0) return exact
    const after = items.findIndex(({ name }, i) => i > at && name === wanted)
    return after >= 0 ? after : items.findIndex(({ name }) => name === wanted)
  }

  /** Entre deux requêtes d'une file, d'une itération à l'autre comprise. Un arrêt l'écourte. */
  const pause = async () => void (delay && !stop && (await Promise.race([new Promise((done) => setTimeout(done, delay)), halted])))

  async function iterate(iteration: number) {
    let jumps = 0
    for (let at = 0; at < items.length; ) {
      const item = items[at]!
      const played = stop ? 'halted' : await Promise.race([play(item, iteration), abandoned]).catch((reason: Failure) => end(reason.code === 'ui.cancelled' ? { type: 'cancelled' } : { type: 'refused', failure: reason }))
      if (!played || played === 'halted') {
        for (const late of items.slice(at)) told(late, iteration, { entry: { ...BLANK, outcome: 'notRun', method: late.method } })
        return
      }
      told(item, iteration, played)
      const { next, stop: isOver } = played.flow
      if (isOver) end({ type: 'script' })
      else if (bail && played.entry.outcome === 'failed') end({ type: 'bail' })
      if (next === null) return
      const wanted = next === undefined ? at + 1 : find(next, at)
      if (wanted < 0 || (next !== undefined && ++jumps > MAX_JUMPS)) end({ type: 'refused', failure: failure('store.missing', { path: String(next) }) })
      at = wanted < 0 ? at + 1 : wanted
      if (at < items.length) await pause()
    }
  }

  let waiting = 0
  async function lane() {
    while (!stop && started < iterations) {
      await iterate(started++)
      // Les files qui attendent déjà joueront tout ce qui reste.
      if (started + waiting >= iterations) return
      waiting++
      await pause()
      waiting--
    }
  }
  await Promise.all(Array.from({ length: Math.min(lanes, iterations) }, lane))
  // Les itérations jamais commencées se comptent, sans une ligne pour chacune de leurs requêtes.
  count.notRun += (iterations - started) * items.length
  const success = (stop === null || (stop as SeriesStop).type === 'script') && count.passed > 0 && count.failed === 0
  return { ...count, unchecked, duration: Date.now() - startedAt, success, stop }
}
