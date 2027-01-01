// Faux cœur, en mémoire : développement, démonstration et tests de l'interface, sans Tauri. Ce n'est pas une preuve
// du vrai cœur. Absent de la version livrée : `scripts/check-dist.mjs` et `src-tauri/build.rs` le vérifient.
//
// Adresse de la page : ?scenario=<nom>&theme=<dark|light|system>&language=<fr|en>&position=<right|bottom>&speed=<n>&latency=<ms>
// Pour une commande précise, les premières fois seulement si `:<fois>` est écrit :
// delay=docOpen:1200:1 l'attend 1200 ms, fail=docRevert:files.read la refuse. Plusieurs : séparées par une virgule.
// vault=<locked|none|refused|damaged> : coffre fermé, dont la phrase est PASSPHRASE (fake/organise.ts).
// scenario=oauth : voir fake/oauth.ts. scenario=series, count, data et kept : exécution en série, voir fake/series.ts. pick=<chemin>|<chemin> : fichiers choisis. refuse=1 : l'utilisateur refuse un accord.
// vague=1 : un fichier refusé ne dit pas de quelle ligne il vient.
// proxy=<hôte:port> : écrit par la première collection, avec account=<nom> : un compte coupé. manual=<hôte> : proxy saisi à la main sur ce poste ; password=1 : avec mot de passe.
// script=<adresse> : le proxy est choisi par un script ; skipped=1 : il est injoignable.
// file=<nom> : fichier à importer (fake/imports.ts). jar=<n> : nombre de cookies du premier bocal (fake/cookies.ts).
// Un fichier joint change ou disparaît : dispatchEvent(new CustomEvent('fake-disk', { detail: { path, size } })), `null` pour le retirer.
// `git pull` au moment voulu : dispatchEvent(new CustomEvent('fake-pull', { detail: { path, http, runtime } })).
// Une requête disparaît du disque, sans que rien ne l'annonce encore : dispatchEvent(new CustomEvent('fake-lose', { detail: { path } })).

import type { Api, RelPath, RequestFile, Session, Startup } from './index'
import { cookieCommands } from './fake/cookies'
import { Core } from './fake/core'
import { nameOf } from './fake/documents'
import { collectionCommands, documentCommands, itemCommands, versionCommands } from './fake/files'
import { importCommands } from './fake/imports'
import { previewCommands, responseCommands, sendCommands, variableCommands, writeClipboard } from './fake/requests'
import { seriesCommands } from './fake/series'
import { failure } from './fake/text'

/** Témoin cherché par les contrôles de livraison. */
const MARKER = 'iamapi-fake-core'

function startup({ world, options, scenario, settings }: Core): Startup {
  const session: Session = {
    tabs: [],
    active: null,
    expanded: { boutique: ['', 'Clients', 'Factures', 'Paiements'], enorme: [''] },
    treeWidth: null,
    responsePosition: options.get('position') === 'bottom' ? 'bottom' : 'right',
    requestShare: [50, 50],
    responseFormat: 'pretty',
  }
  if (world.collections[0]?.id === 'boutique' && !options.has('count')) {
    const [boutique] = world.collections
    for (const path of ['Clients/Lister les clients.yml', 'Clients/Créer un client.yml', 'Paiements/Rembourser.yml']) {
      const found = world.find(boutique!, path)
      const open = world.openItem(boutique!, found, nameOf(found))
      const method = String((found.value as RequestFile).http?.method)
      session.tabs.push({ doc: open.id, collection: 'boutique', path, name: nameOf(found), method, temporary: false })
    }
    session.active = session.tabs[1]!.doc
  }
  const language = options.get('language') === 'en' ? 'en' : 'fr'
  const failures = scenario === 'failing' ? [failure('ui.storage')] : []
  return { version: '0.3.0', language, settings, session, collections: world.collections.map((c) => world.describe(c)), failures }
}

/** Réglages `nom:valeur[:fois]` d'une option. Chaque lecture en consomme une fois. */
function perCommand(option: string | null) {
  const rules = new Map<string, { value: string; left: number }>()
  for (const rule of (option ?? '').split(',')) {
    const [name = '', value = '', times] = rule.split(':')
    rules.set(name, { value, left: times ? Number(times) : Infinity })
  }
  return (name: string) => {
    const rule = rules.get(name)
    return rule && rule.left-- > 0 ? rule.value : null
  }
}

/** Ce que citent les textes des erreurs refusées par `fail`. */
const FACTS = { host: 'proxy.interne.example', port: '3128', limit: '65536', max: '4096', reason: 'access_denied' }
/** Trop de cookies : l'erreur nomme le site qui les a, pas un proxy. */
const factsOf = (code: string) => (code.startsWith('net.cookies_') ? { ...FACTS, host: 'recette.boutique.example' } : FACTS)

/** Chaque commande attend un peu, comme à travers l'application : révèle ce qui suppose une réponse immédiate. */
function slowed(api: Api, options: URLSearchParams): Api {
  const latency = Number(options.getAll('latency').at(-1) ?? 0)
  const [delay, refusal] = [perCommand(options.get('delay')), perCommand(options.get('fail'))]
  return new Proxy(api, {
    get(target, name: keyof Api) {
      const method = target[name] as (...args: Array<unknown>) => unknown
      if (name === 'responseImageUrl') return method
      return async (...args: Array<unknown>) => {
        const [wait, code] = [Number(delay(name) ?? latency), refusal(name)]
        if (wait) await new Promise((done) => setTimeout(done, wait))
        if (code) throw failure(code, factsOf(code))
        return method(...args)
      }
    },
  })
}

type Pull = { path: RelPath; http?: RequestFile['http']; runtime?: RequestFile['runtime'] }

/** Un collègue a changé cette requête de la première collection ; un fichier joint n'est plus le même. */
function followPulls({ world }: Core) {
  addEventListener('fake-disk', (event) => {
    const { path, size } = (event as CustomEvent<{ path: string; size: number | null }>).detail
    if (size === null) world.disk.sizes.delete(path)
    else world.disk.sizes.set(path, size)
  })
  addEventListener('fake-lose', (event) => {
    const { path } = (event as CustomEvent<{ path: RelPath }>).detail
    const [siblings, lost] = [world.siblings(world.collections[0]!, path), world.find(world.collections[0]!, path)]
    siblings.splice(siblings.indexOf(lost), 1)
  })
  addEventListener('fake-pull', (event) => {
    const { path, http, runtime } = (event as CustomEvent<Pull>).detail
    world.changeOutside(world.find(world.collections[0]!, path), (file) => ({ ...file, http: { ...(file.http as object), ...http }, ...(runtime && { runtime }) }))
  })
}

/** Le zoom de la page est celui du navigateur ; dans l'application, Rust règle celui de la webview. */
function leaveZoomToBrowser() {
  addEventListener('keydown', (event) => event.ctrlKey && ['+', '=', '-', '0'].includes(event.key) && event.stopImmediatePropagation(), { capture: true })
}

export function createFake(options: URLSearchParams): Api {
  const core = new Core(options)
  const { world } = core
  const api: Api = {
    async start(onEvent) {
      world.emit = (event) => queueMicrotask(() => onEvent(event))
      document.documentElement.dataset.core = MARKER
      setTimeout(() => {
        for (const collection of world.collections) world.emit({ type: 'collectionChanged', collection: world.describe(collection) })
        world.emit({ type: 'vaultChanged', vault: world.vault })
      }, 5)
      return startup(core)
    },
    responseImageUrl: () => 'data:image/gif;base64,R0lGODdhAQABAIAAAP8AAAAAACwAAAAAAQABAAACAkQBADs=',
    async appReady() {},
    async appQuit() {},
    async sessionSave() {},
    async settingsSave({ settings, proxyPassword }) {
      const { hasPassword } = core.settings.proxy
      if (proxyPassword) world.needVault(null)
      const clientCertificates = settings.clientCertificates.map((one) => ({ ...one, hasPassphrase: one.passphrase === null ? one.hasPassphrase : one.passphrase !== '', passphrase: null }))
      world.globals = Object.entries(JSON.parse(settings.globalVariables || '{}')).map(([name, value]) => ({
        name, value: typeof value === 'string' ? value : JSON.stringify(value),
      }))
      return (core.settings = { ...settings, clientCertificates, proxy: { ...settings.proxy, hasPassword: proxyPassword === null ? hasPassword : proxyPassword !== '' } })
    },
    proxyScriptPick: async () => core.options.get('pick')?.split('|')[0] ?? null,
    certificatePick: async () => core.options.get('pick')?.split('|')[0] ?? null,
    dataFolder: async () => '/home/moi/.local/share/iamapi',
    updateCheck: async () => options.get('newVersion'),
    releasesOpen: async () => { window.open('https://github.com/OmniboxCreator/iamapi-desktop/releases', '_blank', 'noopener,noreferrer') },
    supportOpen: async ({ github }) => {
      window.open(github ? 'https://github.com/sponsors/OmniboxCreator' : 'https://ko-fi.com/iamapi', '_blank', 'noopener,noreferrer')
    },
    clipboardWrite: ({ text }) => writeClipboard(text),
    errorLog: async ({ message }) => console.error(message),
    ...collectionCommands(core),
    ...itemCommands(core),
    ...documentCommands(core),
    ...versionCommands(core),
    ...previewCommands(core),
    ...variableCommands(core),
    ...sendCommands(core),
    ...seriesCommands(core),
    ...responseCommands(core),
    ...importCommands(core),
    ...cookieCommands(core),
  }
  leaveZoomToBrowser()
  followPulls(core)
  return slowed(api, options)
}
