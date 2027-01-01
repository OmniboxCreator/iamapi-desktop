// Collections de la maquette, au format des fichiers OpenCollection.

import type { Entry, EnvironmentFile, ParentFile, RequestFile } from '../index'
import type { CollectionState } from '../types'

export type Item = {
  /** Nom du fichier ou du dossier. */
  segment: string
  children: Array<Item> | null
  value: Record<string, unknown>
  /** Texte que l'analyseur refuse. */
  broken: string | null
  /** Augmente à chaque modification extérieure. */
  version: number
  /** Dossier sans `folder.yml`. */
  isBare?: boolean
}

export type FakeCollection = {
  id: string
  root: string
  item: Item
  environments: Array<Item>
  environment: string | null
  protected: Set<string>
  /** Proxys acceptés, `hôte:port`. */
  proxies: Set<string>
  state: CollectionState
}

export const item = (segment: string, value: object, children: Array<Item> | null = null): Item => ({
  segment,
  children,
  value: value as Record<string, unknown>,
  broken: null,
  version: 1,
})

export const folder = (name: string, children: Array<Item>) =>
  item(name, { info: { name, type: 'folder' }, request: { auth: 'inherit' } } satisfies ParentFile, children)

const COMMON: Array<Entry> = [
  { name: 'Accept', value: 'application/json' },
  { name: 'Accept-Language', value: 'fr-FR' },
  { name: 'X-Request-Id', value: '{{suivi}}' },
  { name: 'X-Magasin', value: '{{magasin}}' },
  { name: 'X-Debug', value: '1', disabled: true },
]

/** Nature de ce fichier dans l'arbre : une page et un script seuls y sont, sans rien à envoyer. */
export const kindOf = ({ info }: Record<string, unknown>) => (['app', 'script'] as const).find((kind) => kind === (info as { type?: string } | undefined)?.type) ?? 'http'

export function request(method: string, name: string, url: string, data?: object): Item {
  const query = url.split('?')[1]?.split('&').map((pair) => pair.split('=')) ?? []
  const file: RequestFile = {
    info: { name, type: 'http' },
    http: {
      method,
      url,
      headers: data ? [{ name: 'Content-Type', value: 'application/json' }, ...COMMON] : COMMON,
      params: query.map(([param, value]) => ({ name: param, value, type: 'query' })),
      ...(data && { body: { type: 'json', data: JSON.stringify(data, null, 2) } }),
      auth: 'inherit',
    },
  }
  return item(`${name}.yml`, file)
}

const environment = (name: string, host: string) =>
  item(`environments/${name}.yml`, {
    name,
    variables: [
      { name: 'host', value: host },
      { name: 'jeton', secret: true },
    ],
  } satisfies EnvironmentFile)

const CUSTOMER = {
  nom: 'Atelier des Tilleuls',
  type: 'professionnel',
  contact: { fonction: 'Achats', courriel: 'achats@tilleuls.example', telephone: '+33 1 99 00 12 34' },
  adresse: { rue: '12 quai des Exemples', code_postal: '75000', ville: 'Paris', pays: 'FR' },
  magasin: '{{magasin}}',
  remise: 12.5,
  newsletter: false,
  etiquettes: ['grossiste', 'fleurs'],
}

const collectionFile = (name: string): ParentFile => ({
  info: { name },
  request: {
    auth: { type: 'bearer', token: '{{jeton}}' },
    variables: [
      { name: 'magasin', value: 'paris-01' },
      { name: 'suivi', value: '3f0c6a1e-8b52-4d0e-9a47-5c1be2f7d960' },
      { name: 'host', value: 'http://localhost:3000' },
    ],
  },
})

export function collections(): Array<FakeCollection> {
  const environments = () => [
    environment('Local', 'http://localhost:8080'),
    environment('Recette', 'https://recette.boutique.example'),
    environment('Production', 'https://api.boutique.example'),
  ]
  const common = () => ({ environment: 'environments/Recette.yml', protected: new Set(['environments/Production.yml']), proxies: new Set<string>(), state: { type: 'ready' } as const })
  const invoices = folder('Factures', [
    request('GET', 'Lister les factures', '{{host}}/factures?statut=emise'),
    request('GET', 'Télécharger le PDF', '{{host}}/factures/F-2026-118/pdf'),
  ])
  return [
    {
      ...common(),
      id: 'boutique',
      root: '/home/moi/projets/boutique',
      environments: environments(),
      item: item('', collectionFile('Boutique'), [
        folder('Clients', [
          request('GET', 'Lister les clients', '{{host}}/clients?page=1&par_page=50'),
          request('POST', 'Créer un client', '{{host}}/clients', CUSTOMER),
          request('PUT', 'Modifier un client', '{{host}}/clients/4182', { remise: 15, newsletter: true }),
          request('DELETE', 'Supprimer un client', '{{host}}/clients/4182'),
        ]),
        { ...invoices, isBare: true },
        folder('Paiements', [
          request('POST', 'Rembourser', '{{host}}/paiements/P-90412/remboursement', { montant: 49.9, devise: 'EUR', motif: 'article_retourne' }),
        ]),
      ]),
    },
    {
      ...common(),
      id: 'supervision',
      root: '/home/moi/projets/supervision',
      environments: environments(),
      item: item('', collectionFile('Supervision'), [
        request('GET', 'État du service', '{{host}}/sante'),
        request('GET', 'Mesures', '{{host}}/mesures?mo=8'),
      ]),
    },
  ]
}

/** Arbre de 10 000 lignes, comme celui des essais de la phase 0. */
export function hugeCollection(): FakeCollection {
  const subjects = ['clients', 'factures', 'devis', 'règlements', 'événements', 'pièces jointes', 'abonnés']
  const verbs: Array<[string, string]> = [['GET', 'Lister les'], ['POST', 'Créer des'], ['PUT', 'Modifier les'], ['DELETE', 'Supprimer les']]
  const children = Array.from({ length: 25 }, (_, a) =>
    folder(`${a} Dossier ${subjects[a % 7]}`, Array.from({ length: 5 }, (_, b) =>
      folder(`${a}.${b} Sous-dossier`, Array.from({ length: 79 }, (_, c) => {
        const [method, verb] = verbs[c % 4]!
        return request(method, `${verb} ${subjects[(a + b + c) % 7]} ${a}.${b}.${c}`, '{{host}}/x')
      })),
    )),
  )
  return { id: 'enorme', root: '/home/moi/enorme', environments: [], environment: null, protected: new Set(), proxies: new Set(), state: { type: 'ready' }, item: item('', collectionFile('Énorme'), children) }
}

/** Coffre de ce poste : `collection`, document qui déclare, nom. */
export const secretKey = (collection: string, path: string, name: string) => `${collection}\n${path}\n${name}`

export function vault(): Map<string, string> {
  const values: Array<[string, string]> = [['Local', 'dev-0000'], ['Recette', 'rec-7f3a91c2'], ['Production', 'prd-c81e02d4']]
  return new Map(
    ['boutique', 'supervision'].flatMap((collection) =>
      values.flatMap(([name, value]): Array<[string, string]> => {
        const key = (secret: string) => secretKey(collection, `environments/${name}.yml`, secret)
        return [[key('jeton'), value], [key('secret_client'), `oauth-${value}`]]
      }),
    ),
  )
}
