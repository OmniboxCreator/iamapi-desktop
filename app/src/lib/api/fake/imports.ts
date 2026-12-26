// Imports du faux cœur : fichiers Postman tout faits, choisis par l'adresse de la page, et commandes curl.
// file=<postman|environment|large|hostile|broken|none> : ce que rend le dialogue du système. `none` : l'utilisateur renonce.

import example from '../../../../src-tauri/src/example.json'
import type { Commands, Entry, EnvironmentFile, FileVariable, RequestFile } from '../index'
import type { Failure, ImportLine, ImportPlan, ImportStatus, RelPath, SecretPlace } from '../types'
import type { Core } from './core'
import { type FakeCollection, item, type Item, secretKey } from './data'
import { documentCommands, fileOf, foldersFirst, freeEnvironment, freeSegment } from './files'
import { serverOf } from './preview'
import { failure } from './text'

/** Élément du fichier importé. Sans `file` : rien n'est créé pour lui. */
type Part = { at: Array<string>; name: string; file?: Item; isRequest?: boolean; status?: ImportStatus; reasons?: Array<Failure> }
/** `at` : dossier du secret dans le fichier, vide pour la collection. */
type Source = { kind: ImportPlan['kind']; name: string; parts: Array<Part>; secrets: Array<{ name: string; at: Array<string>; value: string }> }
type Destination = { collection: string | null; parent: RelPath }

const request = (name: string, method: string, url: string) => item(`${name}.yml`, { info: { name, type: 'http' }, http: { method, url, auth: 'inherit' } } satisfies RequestFile)
const folder = (name: string) => item(name, { info: { name, type: 'folder' }, request: { auth: 'inherit' } }, [])
const asked = (at: Array<string>, name: string, method = 'GET', ...reasons: Array<Failure>): Part => ({ at, name, isRequest: true, file: request(name, method, `{{base_url}}/${name.toLowerCase().replaceAll(' ', '-')}`), reasons })
const lost = (at: Array<string>, name: string, isRequest: boolean, ...reasons: Array<Failure>): Part => ({ at, name, isRequest, status: 'ignored', reasons })
const holder = (at: Array<string>, name: string): Part => ({ at, name, file: folder(name) })

const postman = (): Source => ({
  kind: 'postmanCollection',
  name: 'Achats',
  parts: [
    lost([], 'Pre-request Script', false, failure('import.script', { name: 'Pre-request' })),
    holder([], 'Commandes'),
    asked(['Commandes'], 'Lister les commandes'),
    lost(['Commandes', 'Lister les commandes'], '200 OK', false, failure('import.example')),
    asked(['Commandes'], 'Créer une commande', 'POST', failure('import.script', { name: 'Tests' }), failure('import.dynamic', { name: '{{$guid}}' })),
    asked(['Commandes'], 'Créer une commande', 'POST'),
    asked(['Commandes'], 'Annuler une commande', 'DELETE'),
    holder(['Commandes'], 'Retours'),
    asked(['Commandes', 'Retours'], 'Déclarer un retour', 'POST'),
    asked(['Commandes', 'Retours'], 'Joindre une photo', 'POST', failure('import.file', { path: 'C:\\Users\\moi\\Bureau\\retour.jpg' })),
    holder([], 'Fournisseurs'),
    asked(['Fournisseurs'], 'Lister les fournisseurs'),
    asked(['Fournisseurs'], 'Contrôler une signature', 'POST', failure('import.auth', { type: 'Hawk' })),
    lost(['Fournisseurs'], 'Rechercher un fournisseur', true, failure('import.protocol', { type: 'GraphQL' })),
    asked([], 'État du service'),
  ],
  secrets: [
    { name: 'jeton_achats', at: [], value: 'ach-51c0ffee' },
    { name: 'cle_partenaire', at: ['Fournisseurs'], value: 'par-90ab12cd' },
  ],
})

const environment = (): Source => ({
  kind: 'postmanEnvironment',
  name: 'Recette',
  parts: [
    { at: [], name: 'base_url' },
    { at: [], name: 'jeton_achats' },
    { at: [], name: 'date_du_jour', status: 'degraded', reasons: [failure('import.dynamic', { name: '{{$isoTimestamp}}' })] },
  ],
  secrets: [{ name: 'jeton_achats', at: [], value: 'ach-rec-51c0ffee' }],
})

/** 10 000 requêtes, dont une sur cent en partie et trois perdues. */
function large(): Source {
  const parts = Array.from({ length: 125 }, (_, i) => {
    const at = `Dossier ${i}`
    return [holder([], at), ...Array.from({ length: 80 }, (_, j) => (i % 50 === 7 && j === 5 ? lost([at], `Abonnement ${i}.${j}`, true, failure('import.protocol', { type: 'GraphQL' })) : asked([at], `Lire la mesure ${i}.${j}`, 'GET', ...(j === 42 ? [failure('import.script', { name: 'Tests' })] : []))))]
  }).flat()
  return { kind: 'postmanCollection', name: 'Mesures du parc', parts, secrets: [] }
}

/** Écrit pour nuire : balises, texte renversé, retours à la ligne, nom sans fin. */
const hostile = (): Source => ({
  kind: 'postmanCollection',
  name: '<img src=x onerror=alert(1)>',
  parts: [
    asked([], '<script>document.title="pris"</script>'),
    asked([], '\u202Efdp.exe'),
    asked([], 'deux\nlignes {{jeton}}'),
    asked([], 'x'.repeat(3000)),
    lost([], '{param}', true, failure('import.protocol', { type: '<b onmouseover=alert(1)>GraphQL</b>' })),
  ],
  secrets: [{ name: '<i>cle</i>', at: [], value: 'secret-hostile' }],
})

const FILES: Record<string, () => Source> = { postman, environment, large, hostile }

type Planned = { plan: ImportPlan; source: Source; to: Destination; roots: Array<Item> }
type Done = { collection: FakeCollection; isNew: boolean; made: Array<[Item, string]>; secrets: Array<string> }

/** Un caractère qu'un système refuse dans un nom de fichier devient un tiret. */
const segmentOf = (name: string) => name.replace(/[<>:"/\\|?*\u0000-\u001F\u202A-\u202E]/g, '-').slice(0, 80)

/** Éléments de ce dossier, absents peut-être, dont le coffre garde les secrets : leur nom est pris, sinon l'import les remplacerait. */
function claimed(core: Core, { id }: FakeCollection, folder: RelPath): Array<Item> {
  const place = `${id}\n${folder ? `${folder}/` : ''}`
  const inside = [...core.world.secrets.keys()].filter((key) => key.startsWith(place)).map((key) => key.slice(place.length).split('\n')[0]!)
  return inside.map((path) => item(path.split('/')[0]!, {}))
}

/** Range chaque élément dans un arbre neuf, sans toucher à la collection : ce que montre le plan est ce qui sera écrit. */
function lay(core: Core, source: Source, to: Destination, name: string): Omit<Planned, 'source' | 'to'> {
  const target = to.collection === null ? null : core.world.collection(to.collection)
  const [lines, roots] = [[] as Array<ImportLine>, [] as Array<Item>]
  const line = (part: Pick<Part, 'at' | 'name' | 'isRequest' | 'status' | 'reasons'>, path: RelPath | null, renamed: boolean) =>
    lines.push({ source: [...part.at, part.name].join(' / '), request: part.isRequest ?? false, status: part.status ?? (part.reasons?.length ? 'degraded' : 'converted'), target: path, renamed, reasons: part.reasons ?? [] })
  const isEnvironment = source.kind === 'postmanEnvironment'
  let prefix = ''
  let first = roots
  if (isEnvironment) {
    const variables = source.parts.map((part): FileVariable => (source.secrets.some((secret) => secret.name === part.name) ? { name: part.name, secret: true } : { name: part.name, value: `${part.name}.exemple` }))
    const { segment, name: free } = freeEnvironment(target ? [...target.environments, ...claimed(core, target, 'environments').map((one) => ({ ...one, segment: `environments/${one.segment}` }))] : [], segmentOf(name))
    const isRenamed = free !== segmentOf(name)
    roots.push(item(segment, { name: isRenamed ? free : name, variables } satisfies EnvironmentFile))
    line({ at: [], name }, segment, isRenamed)
    for (const part of source.parts) line(part, segment, false)
    prefix = segment
  } else if (target) {
    const own = folder(name)
    own.segment = freeSegment([...(core.world.find(target, to.parent).children ?? []), ...claimed(core, target, to.parent)], segmentOf(name), '')
    roots.push(own)
    first = own.children!
    prefix = [to.parent, own.segment].filter(Boolean).join('/')
    line({ at: [], name }, prefix, own.segment !== segmentOf(name))
  }
  const folders = new Map<string, { path: RelPath; items: Array<Item> }>([['', { path: prefix, items: first }]])
  for (const part of isEnvironment ? [] : source.parts) {
    const inside = folders.get(part.at.join('\n'))
    if (!part.file || !inside) {
      line(part, null, false)
      continue
    }
    const made = structuredClone(part.file)
    const extension = made.children ? '' : '.yml'
    made.segment = freeSegment(inside.items, segmentOf(part.name), extension)
    inside.items.push(made)
    const path = [inside.path, made.segment].filter(Boolean).join('/')
    if (made.children) folders.set([...part.at, part.name].join('\n'), { path, items: made.children })
    line(part, path, made.segment !== `${segmentOf(part.name)}${extension}`)
  }
  const secrets = source.secrets.map(({ name: secret, at }): SecretPlace => {
    const path = isEnvironment ? prefix : folders.get(at.join('\n'))!.path
    return { name: secret, scope: isEnvironment ? path.replace(/^environments\/(.*)\.yml$/, 'environment/$1') : path ? `folder/${path}` : 'collection' }
  })
  return { plan: { id: core.nextId('import'), kind: source.kind, name, requests: lines.filter((one) => one.request).length, secrets, lines }, roots }
}

const everyItem = (items: Array<Item>): Array<Item> => items.flatMap((one) => [one, ...everyItem(one.children ?? [])])

/** Retire ce que l'import a créé et que personne n'a touché. Rend ce qui reste. */
function undo(core: Core, { collection, isNew, made, secrets }: Done): Array<RelPath> {
  const drafts = new Set([...core.world.open.values()].filter((open) => open.draft).map((open) => open.item))
  const untouched = new Set(made.filter(([one, before]) => !drafts.has(one) && JSON.stringify(one.value) === before).map(([one]) => one))
  const sweep = (items: Array<Item>): Array<Item> => items.filter((one) => {
    if (one.children) one.children = sweep(one.children)
    return !untouched.has(one) || Boolean(one.children?.length)
  })
  collection.item.children = sweep(collection.item.children ?? [])
  collection.environments = collection.environments.filter((one) => !untouched.has(one))
  for (const key of secrets) core.world.secrets.delete(key)
  const mine = new Set(made.map(([one]) => one))
  // Jamais enregistrée, une requête n'a de place que dans la collection : elle la garde.
  const isHeld = isNew && [...core.world.open.values()].some((open) => open.collection === collection && !open.item && core.world.toDoc(open).state === 'draft')
  const kept: Array<RelPath> = isHeld ? ['opencollection.yml'] : []
  kept.push(...collection.environments.filter((one) => isNew || mine.has(one)).map((one) => one.segment))
  const visit = (items: Array<Item>, parent: RelPath) => {
    for (const one of items) {
      const path = parent ? `${parent}/${one.segment}` : one.segment
      // Un dossier qui ne reste que pour son contenu n'a pas à se dire.
      if (one.children ? mine.has(one) && !untouched.has(one) : isNew || mine.has(one)) kept.push(path)
      if (one.children) visit(one.children, path)
    }
  }
  visit(collection.item.children, '')
  if (isNew && !kept.length) core.world.collections.splice(core.world.collections.indexOf(collection), 1)
  else {
    core.treeChanged(collection.id)
    core.world.emit({ type: 'collectionChanged', collection: core.world.describe(collection) })
  }
  return kept
}

export function importCommands(core: Core) {
  /** Rust prépare son plan sur un autre fil ; ici, 10 000 requêtes se préparent au chargement de la page, pour ne pas se mesurer. */
  const large = core.options.get('file') === 'large' ? prepare(FILES.large!(), { collection: null, parent: '' }) : null
  let planned: Planned | null = null
  let done: (Done & { id: string }) | null = null
  let writing: { id: string; isStopped: boolean } | null = null
  /** `writing=<ms>` : durée de l'écriture, où elle s'annule. */
  async function write(id: string, total: number) {
    const [steps, ms] = [20, Number(core.options.get('writing') ?? 0)]
    const current = (writing = { id, isStopped: false })
    for (let step = 1; ms && step <= steps; step++) {
      await new Promise((next) => setTimeout(next, ms / steps))
      if (current.isStopped) throw failure('ui.cancelled')
      core.world.emit({ type: 'importProgress', plan: id, written: Math.round((total * step) / steps), total })
    }
    writing = null
  }
  function prepare(source: Source, to: Destination, name = source.name): Planned {
    return { source, to, ...lay(core, source, to, name) }
  }
  const known = (id: string) => {
    if (planned?.plan.id !== id) throw failure('import.gone')
    return planned
  }
  return {
    curlOpen: (args) => openCurl(core, args),
    async examplePlan() {
      const parts = example.item.map(({ name, request: { method, url, body } }): Part => ({
        at: [], name, isRequest: true,
        file: item(name + '.yml', { info: { name, type: 'http' }, http: { method, url, ...(body && { body: { type: 'json', data: body.raw } }) } } satisfies RequestFile),
      }))
      planned = prepare({ kind: 'postmanCollection', name: example.info.name, parts, secrets: [] }, { collection: null, parent: '' })
      return planned.plan
    },
    async importPick(to) {
      const file = core.options.get('file') ?? 'postman'
      if (file === 'none') return null
      if (!FILES[file]) throw failure('import.format')
      planned = large && to.collection === null ? large : prepare(FILES[file](), to)
      return planned.plan
    },
    async importPlace({ plan, name, collection, parent }) {
      planned = prepare(known(plan).source, { collection, parent }, name)
      return planned.plan
    },
    async importApply({ plan: id }) {
      const { plan, source, to, roots } = known(id)
      const isNew = to.collection === null
      if (source.secrets.length) core.world.needVault(isNew ? null : core.world.collection(to.collection))
      // Le dossier où créer la collection : refermer ce dialogue ne crée rien.
      if (isNew && core.options.get('refuse')) return null
      await write(id, plan.lines.length)
      const isEnvironment = source.kind === 'postmanEnvironment'
      if (isNew) core.world.collections.push({ id: core.nextId('importee'), root: `/home/moi/projets/${segmentOf(plan.name)}`, item: item('', { info: { name: plan.name }, request: {} }, []), environments: [], environment: null, protected: new Set(), proxies: new Set(), state: { type: 'ready' } })
      const collection = isNew ? core.world.collections.at(-1)! : core.world.collection(to.collection)
      const siblings = isEnvironment ? collection.environments : core.world.find(collection, to.parent).children!
      siblings.push(...roots)
      if (!isEnvironment) foldersFirst(siblings)
      const secrets = plan.secrets.map(({ name, scope }, i) => {
        const key = secretKey(collection.id, fileOf(scope), name)
        core.world.secrets.set(key, source.secrets[i]!.value)
        return key
      })
      done = { id, collection, isNew, secrets, made: everyItem(roots).map((one) => [one, JSON.stringify(one.value)]) }
      planned = null
      core.world.emit({ type: 'collectionChanged', collection: core.world.describe(collection) })
      if (!isNew) core.treeChanged(collection.id)
      return { collection: collection.id, lines: plan.lines }
    },
    async importUndo({ plan: id }) {
      if (writing?.id === id) {
        writing.isStopped = true
        writing = null
        return []
      }
      if (done?.id !== id) throw failure('import.gone')
      const kept = undo(core, done)
      done = null
      return kept
    },
  } satisfies Partial<Commands>
}

// ---- Commande curl

const VALUED: Record<string, string> = { X: 'request', H: 'header', d: 'data', u: 'user', b: 'cookie', x: 'proxy', E: 'cert', o: 'output', m: 'max-time' }
const SILENT = ['s', 'L', 'i', 'v', 'silent', 'location', 'include', 'verbose', 'compressed']

/** Mots d'une ligne de commande : guillemets simples, doubles, et suite à la ligne. */
const words = (text: string) => [...text.replace(/\\\r?\n/g, ' ').matchAll(/(?:'([^']*)'|"((?:\\.|[^"\\])*)"|([^\s'"]+))/g)].map(([, single, double, bare]) => single ?? double?.replace(/\\(.)/g, '$1') ?? bare!)

function readCurl(text: string) {
  const found: { [option: string]: Array<string> } = {}
  const [leftOut, rest] = [[] as Array<string>, words(text).slice(1)]
  let isInsecure = false
  while (rest.length) {
    const word = rest.shift()!
    const name = word.replace(/^--?/, '')
    const option = VALUED[name] ?? name.replace(/^data-(raw|binary)$/, 'data')
    if (!word.startsWith('-')) (found.url ??= []).push(word)
    else if (name === 'k' || name === 'insecure') isInsecure = true
    else if (['request', 'header', 'data', 'user', 'cookie', 'url'].includes(option)) (found[option] ??= []).push(rest.shift() ?? '')
    else if (!SILENT.includes(name)) {
      leftOut.push(word)
      if (rest[0] && !rest[0].startsWith('-') && Object.values(VALUED).includes(option)) rest.shift()
    }
  }
  return { found, leftOut, isInsecure }
}

async function openCurl(core: Core, { text, collection }: { text: string; collection: string | null }) {
  const { found, leftOut, isInsecure } = readCurl(text)
  const url = found.url?.[0]
  if (!url) throw failure('ui.curl.no_address')
  const doc = await documentCommands(core).docNew({ collection })
  const open = core.world.document(doc.id)
  const secrets: Array<FileVariable> = []
  /** La valeur va au coffre avant d'atteindre le brouillon. */
  const stored = (name: string, value: string) => {
    core.world.secrets.set(secretKey(collection ?? '', open.id, name), value)
    secrets.push({ name, secret: true })
    return `{{${name}}}`
  }
  const headers = (found.header ?? []).map((line): Entry => {
    const [, name = line, value = ''] = line.match(/^([^:]+):\s*(.*)$/) ?? []
    const [, scheme = '', token = value] = value.match(/^(Bearer |Basic )(.*)$/i) ?? []
    return { name, value: /^(authorization|cookie)$/i.test(name) ? `${scheme}${stored('jeton', token)}` : value }
  })
  if (found.cookie) headers.push({ name: 'Cookie', value: stored('cookie', found.cookie.join('; ')) })
  const [username, password = ''] = found.user?.[0]?.split(':') ?? []
  const data = found.data?.join('&')
  const value: RequestFile = {
    http: { method: found.request?.[0] ?? (data === undefined ? 'GET' : 'POST'), url, headers, ...(data !== undefined && { body: { type: 'json', data } }), auth: username === undefined ? 'inherit' : { type: 'basic', username, password: stored('mot_de_passe', password) } },
    ...(secrets.length && { runtime: { variables: secrets } }),
  }
  open.draft = { type: 'value', value }
  if (isInsecure) open.unchecked.add(serverOf(url)!)
  const reasons = leftOut.map((option) => failure('import.curl_option', { option }))
  return { doc: core.world.toDoc(open), lines: [{ source: 'curl', request: true, status: reasons.length ? ('degraded' as const) : ('converted' as const), target: null, renamed: false, reasons }] }
}
