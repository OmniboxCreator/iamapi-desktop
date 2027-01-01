import { expect, test } from 'vitest'
import type { SeriesEntry, SeriesItem } from '../types'
import { type Flow, type Plan, runSeries } from './runner'

const item = (path: string): SeriesItem => ({ path: `${path}.yml`, name: path.split('/').at(-1)!, method: 'GET', tags: [], tested: false, scripted: false, failure: null })
const played = (outcome: SeriesEntry['outcome'] = 'passed', flow: Flow = {}, status = 200) => ({
  entry: { outcome, method: 'GET', address: '', status, duration: 1, size: 0, checks: [], journal: [], error: null, kept: true },
  flow,
})

/** Joue ces requêtes ; `play` : par nom, ce que donne chacune. */
async function run(paths: Array<string>, play: (name: string, iteration: number) => ReturnType<typeof played> | Promise<ReturnType<typeof played>>, more: Partial<Plan> = {}) {
  const entries: Array<SeriesEntry> = []
  const summary = await runSeries({
    items: paths.map(item),
    iterations: 1,
    lanes: 1,
    delay: 0,
    bail: false,
    play: async ({ path }, iteration) => play(path.replace('.yml', ''), iteration),
    tell: (entry) => entries.push(entry),
    cancelled: new Promise(() => {}),
    ...more,
  })
  return { summary, told: entries.map(({ path, iteration, outcome }) => `${iteration} ${path.replace('.yml', '')} ${outcome}`), entries }
}

test('l’ordre donné, itération par itération', async () => {
  const { summary, told, entries } = await run(['b', 'a'], () => played(), { iterations: 2 })
  expect(told).toEqual(['0 b passed', '0 a passed', '1 b passed', '1 a passed'])
  expect(entries.map(({ rank }) => rank)).toEqual([0, 1, 2, 3])
  expect(summary).toMatchObject({ passed: 4, failed: 0, notRun: 0, success: true, stop: null })
})

test('un saut va au chemin d’abord, puis au nom, le premier après la requête qui joue', async () => {
  const jump = (to: string) => (name: string) => played('passed', name === 'x/a' ? { next: to } : {})
  expect((await run(['x/a', 'b', 'y/c', 'c'], jump('c'))).told).toEqual(['0 x/a passed', '0 c passed'])
  expect((await run(['x/a', 'b', 'y/c', 'z/c'], jump('c'))).told).toEqual(['0 x/a passed', '0 y/c passed', '0 z/c passed'])
  expect((await run(['w/c', 'x/a', 'b', 'y/c'], jump('c'))).told).toEqual(['0 w/c passed', '0 x/a passed', '0 y/c passed'])
})

test('une étape introuvable fait échouer la série et le dit', async () => {
  const { summary, told } = await run(['a', 'b'], (name) => played('passed', name === 'a' ? { next: 'absente' } : {}))
  expect(told).toEqual(['0 a passed', '0 b notRun'])
  expect(summary).toMatchObject({ success: false, notRun: 1, stop: { type: 'refused', failure: { params: { path: 'absente' } } } })
})

test('une boucle sans fin s’arrête', async () => {
  const { summary } = await run(['a'], () => played('passed', { next: 'a' }))
  expect(summary).toMatchObject({ success: false, stop: { type: 'refused' } })
})

test('`null` finit l’itération, `stopExecution` finit la série', async () => {
  const end = await run(['a', 'b'], () => played('passed', { next: null }), { iterations: 2 })
  expect(end.told).toEqual(['0 a passed', '1 a passed'])
  const stopped = await run(['a', 'b'], () => played('passed', { stop: true }), { iterations: 3 })
  expect(stopped.told).toEqual(['0 a passed', '0 b notRun'])
  expect(stopped.summary).toMatchObject({ notRun: 5, success: true, stop: { type: 'script' } })
})

test('premier échec : les autres sont dites pas jouées', async () => {
  const { summary, told } = await run(['a', 'b', 'c'], (name) => played(name === 'b' ? 'failed' : 'passed'), { bail: true, iterations: 2 })
  expect(told).toEqual(['0 a passed', '0 b failed', '0 c notRun'])
  expect(summary).toMatchObject({ passed: 1, failed: 1, notRun: 4, success: false, stop: { type: 'bail' } })
})

test('premier échec : ce qui est en vol dans une autre file finit', async () => {
  const late = () => new Promise<ReturnType<typeof played>>((done) => setTimeout(() => done(played()), 5))
  const { told } = await run(['a', 'b'], (_, iteration) => (iteration ? late() : played('failed')), { bail: true, iterations: 2, lanes: 2 })
  expect(told).toEqual(['0 a failed', '0 b notRun', '1 a passed', '1 b notRun'])
})

test('renoncer abandonne la requête en vol, délai compris', async () => {
  let cancel = () => {}
  const cancelled = new Promise<void>((done) => (cancel = done))
  const flying = await run(['a', 'b'], async (name) => (name === 'b' ? new Promise<never>(() => setTimeout(cancel, 5)) : played()), { cancelled })
  expect(flying.told).toEqual(['0 a passed', '0 b notRun'])
  expect(flying.summary.stop).toEqual({ type: 'cancelled' })
  const waiting = await run(['a', 'b'], () => played(), { delay: 60_000, cancelled: new Promise<void>((done) => setTimeout(done, 5)) })
  expect(waiting.told).toEqual(['0 a passed', '0 b notRun'])
})

test('le délai vaut aussi entre deux itérations, ni avant la première ni après la dernière', async () => {
  const startedAt = Date.now()
  const { told } = await run(['a'], () => played(), { iterations: 3, delay: 40 })
  const spent = Date.now() - startedAt
  expect(told).toHaveLength(3)
  expect(spent).toBeGreaterThanOrEqual(78)
  expect(spent).toBeLessThan(118)
  // Arrêtée pendant ce délai, l'itération suivante n'a pas commencé : elle n'a aucune ligne.
  const cut = await run(['a', 'b'], () => played('passed', { next: null }), { iterations: 2, delay: 60_000, cancelled: new Promise<void>((done) => setTimeout(done, 5)) })
  expect(cut.told).toEqual(['0 a passed'])
  expect(cut.summary).toMatchObject({ notRun: 2, stop: { type: 'cancelled' } })
})

test('un accord refusé arrête la série', async () => {
  const { summary } = await run(['a', 'b'], () => Promise.reject({ code: 'ui.x', params: {}, field: null }))
  expect(summary).toMatchObject({ notRun: 2, success: false, stop: { type: 'refused', failure: { code: 'ui.x' } } })
})

test('plusieurs itérations de front, chacune dans son ordre', async () => {
  let [flying, most] = [0, 0]
  const slow = async () => {
    most = Math.max(most, ++flying)
    await new Promise((done) => setTimeout(done, 2))
    flying--
    return played()
  }
  const { told } = await run(['a', 'b'], slow, { iterations: 5, lanes: 3 })
  expect(most).toBe(3)
  for (const iteration of [0, 1, 2, 3, 4]) expect(told.filter((line) => line.startsWith(`${iteration} `))).toEqual([`${iteration} a passed`, `${iteration} b passed`])
})

test('rien n’a joué : ce n’est pas une réussite ; un 404 sans test se compte', async () => {
  expect((await run([], () => played())).summary.success).toBe(false)
  expect((await run(['a'], () => played('skipped'))).summary.success).toBe(false)
  expect((await run(['a'], () => played('passed', {}, 404))).summary).toMatchObject({ unchecked: 1, success: true })
})
