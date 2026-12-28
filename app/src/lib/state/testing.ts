// Cœur factice des tests de logique : chaque commande réussit tout de suite, sauf celles que le test remplace.

import type { Api, AppEvent, Collection, Doc, RequestFile, Startup, Tab } from '../api'
import { Workspace } from './workspace.svelte'

export const failure = (code: string, params: Record<string, string> = {}) => ({ code, params, field: null })
export const later = (ms: number) => new Promise<void>((done) => setTimeout(done, ms))
/** Promesse que le test tient ou rompt quand il veut. */
export const pending = <Value>() => Promise.withResolvers<Value>()

export const collection: Collection = {
  id: 'c',
  scriptScope: 'c',
  name: 'Boutique',
  root: '/boutique',
  allowedFiles: [],
  allowedCertificates: [],
  state: { type: 'ready' },
  environments: ['Recette', 'Production'].map((name) => ({ path: `environments/${name}.yml`, name, color: null, address: null, protected: name === 'Production', failure: null })),
  environment: 'environments/Recette.yml',
}
export const PRODUCTION = 'environments/Production.yml'

export const request = (id: string, more: Partial<Doc> = {}, http: RequestFile['http'] = {}): Doc => ({
  id,
  collection: 'c',
  path: `Clients/${id}.yml`,
  kind: 'request',
  name: id,
  content: { type: 'value', value: { http: { method: 'GET', url: '{{host}}/clients', auth: 'inherit', ...http } } },
  revision: 1,
  base: 'v1',
  state: 'saved',
  issues: [],
  ...more,
})
const tabOf = (doc: Doc): Tab => ({ doc: doc.id, collection: doc.collection, path: doc.path, name: doc.name, method: 'GET', temporary: false })

export type Call = [name: string, args: Record<string, unknown>]

/** Fenêtre ouverte sur ces documents, le premier actif et lu ; les autres onglets ne sont pas encore lus. */
export async function openWith(docs: Array<Doc>, commands: { [Name in keyof Api]?: (args: never) => unknown } = {}, environment = collection.environment) {
  const calls: Array<Call> = []
  let emit: (event: AppEvent) => void = () => {}
  const opened = { ...collection, environment }
  const startup = {
    language: 'fr',
    version: '0.3.0',
    settings: { language: 'fr', theme: 'dark', zoom: 100, temporaryTabs: true, globalVariables: '', timeoutMs: 30_000 },
    session: { tabs: docs.map(tabOf), active: docs[0]?.id ?? null, expanded: {}, treeWidth: null, responsePosition: 'right', requestShare: [50, 50], responseFormat: 'pretty' },
    collections: [opened],
    failures: [],
  } as unknown as Startup
  const usual: Record<string, (args: never) => unknown> = {
    start: (() => startup) as never,
    docRead: ({ doc }: { doc: string }) => docs.find((other) => other.id === doc),
    docDraft: () => ({ state: 'draft', issues: [] }),
    requestPreview: ({ environment: used }: { environment: string }) => ({ method: '', address: `https://${used}/clients`, headers: [], missing: [], writes: [] }),
    requestSend: () => ({ response: 'r', checks: [], status: 200, reason: 'OK', timings: { total: 1 }, redirects: [] }),
    variablesList: () => [],
    collectionTree: () => [],
    settingsSave: ({ settings }: { settings: unknown }) => settings,
  }
  const api = new Proxy({} as Api, {
    get: (_, name: string) => async (args: never) => {
      calls.push([name, args])
      if (name === 'start') emit = args as unknown as typeof emit
      return (commands[name as keyof Api] ?? usual[name])?.(args)
    },
  })
  const ws = new Workspace(api)
  await ws.boot()
  await ws.loadActive()
  await later(0)
  return { ws, doc: ws.doc!, calls, names: () => calls.map(([name]) => name), last: (name: string) => calls.findLast(([other]) => other === name)?.[1], emit: (event: AppEvent) => emit(event) }
}

/** Laisse passer les promesses déjà tenues. */
export const settled = () => later(0)
