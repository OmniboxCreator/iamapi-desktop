// Ce que partagent les commandes du faux cœur.

import type { SendId, Settings } from '../types'
import { Jars } from './cookies'
import { authorized, crowded, joining, throughProxy } from './compose'
import { collections, type FakeCollection, hugeCollection, item, secretKey, vault } from './data'
import { World } from './documents'
import { Tokens } from './oauth'
import { faulty, inherited, STATES, VAULTS } from './organise'
import type { Answer, View } from './server'
import { seriesCollections } from './series-data'
import { failure } from './text'

export type Scenario =
  | 'main' | 'first' | 'certificate' | 'network' | 'missing' | 'conflict' | 'unreadable' | 'misshapen' | 'slow' | 'tree' | 'failing'
  | 'inherited' | 'faulty' | 'unreachable' | 'absent' | 'copied' | 'cloned' | 'renewed' | 'files' | 'oauth' | 'variables' | 'series'

const OTHERS: Partial<Record<Scenario, (options: URLSearchParams) => Array<FakeCollection>>> = { inherited, faulty, files: joining, oauth: authorized, variables: crowded, series: seriesCollections }

/** Commande que personne n'appelle encore : un refus visible, jamais un succès muet. */
export const unavailable = () => Promise.reject(failure('fake.unavailable'))

const BROKEN = 'info:\n  name: Exporter les clients\n  type: http\nhttp:\n  method: GET\n  url: "{{host}}/clients/export\n  auth: inherit\n'

function openedCollections(scenario: Scenario, options: URLSearchParams): Array<FakeCollection> {
  const proxy = options.get('proxy')
  if (scenario === 'first') return []
  if (scenario === 'tree') return [hugeCollection()]
  const list = (OTHERS[scenario] ?? collections)(options)
  if (proxy) throughProxy(list, proxy, options.get('account'))
  list[0]!.state = STATES[scenario] ?? list[0]!.state
  // Du YAML correct, mais pas la forme attendue : `headers: oops`.
  if (scenario === 'misshapen') {
    const create = list[0]!.item.children![0]!.children![1]!
    create.value = { ...create.value, http: { ...(create.value.http as object), headers: 'oops' } }
  }
  if (scenario === 'unreadable') {
    const broken = item('Exporter les clients.yml', { info: { name: 'Exporter les clients' }, http: { method: 'GET' } })
    list[0]!.item.children![0]!.children!.push({ ...broken, broken: BROKEN })
  }
  return list
}

export class Core {
  readonly scenario: Scenario
  readonly speed: number
  readonly world: World
  readonly sending = new Map<SendId, () => void>()
  readonly cancelled = new Set<SendId>()
  /** Envois et séries qui attendent des valeurs `{{?…}}`. */
  readonly asked = new Map<SendId, (values: Array<string> | null) => void>()
  readonly responses = new Map<string, Answer>()
  readonly views = new Map<string, View>()
  readonly tokens = new Tokens(this)
  readonly jars: Jars
  settings: Settings
  #count = 0

  constructor(readonly options: URLSearchParams) {
    this.scenario = (options.get('scenario') ?? 'main') as Scenario
    this.speed = Number(options.get('speed') ?? 1)
    const values = vault()
    if (['missing', 'renewed'].includes(this.scenario)) values.delete(secretKey('boutique', 'environments/Recette.yml', 'jeton'))
    this.world = new World(openedCollections(this.scenario, options), values)
    const [manual, script] = [options.get('manual'), options.get('script')]
    this.settings = {
      language: 'system',
      theme: (options.get('theme') ?? 'dark') as Settings['theme'],
      zoom: 100,
      temporaryTabs: true,
      globalVariables: '',
      timeoutMs: 30_000,
      followRedirects: true,
      maxRedirects: 5,
      verifyTls: true,
      certificateAuthority: null,
      clientCertificates: [],
      proxy: { mode: manual ? 'manual' : script ? 'script' : 'system', protocol: 'http', host: manual ?? '', port: null, username: manual ? 'j.martin' : '', method: 'basic', hasPassword: options.has('password'), bypass: [], script: script ?? '' },
    }
    this.jars = new Jars(options)
    this.world.vault = VAULTS[options.get('vault') ?? 'ready']!
  }

  nextId = (prefix: string) => `${prefix}-${++this.#count}`

  /** Rejette avec `ui.cancelled` dès que `sendCancel` cite cet envoi. */
  async cancellable<Result>(send: SendId, work: Promise<Result>): Promise<Result> {
    const cancelled = new Promise<never>((_, reject) => this.sending.set(send, () => reject(failure('ui.cancelled'))))
    try {
      return await Promise.race([work, cancelled])
    } finally {
      this.sending.delete(send)
    }
  }

  view(id: string): View {
    const found = this.views.get(id)
    if (!found) throw failure('ui.view_invalid')
    return found
  }
  response(id: string): Answer {
    const found = this.responses.get(id)
    if (!found) throw failure('ui.view_invalid')
    return found
  }
  treeChanged = (collection: string) => this.world.emit({ type: 'treeChanged', collection })
}
