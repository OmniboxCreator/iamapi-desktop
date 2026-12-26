// Situations des écrans qui rangent une collection : environnements qui héritent, fichiers fautifs, copie, coffre fermé.

import type { EnvironmentFile, ParentFile, RequestFile } from '../index'
import type { CollectionState, Vault } from '../types'
import { collections, type FakeCollection, item } from './data'
import { failure } from './text'

const environmentItem = (name: string, file: EnvironmentFile) => item(`environments/${name}.yml`, { name, ...file })

/** Environnements d'une équipe : un parent commun, une couleur, des variantes, une valeur typée. */
const HEALTHY = () => [
  environmentItem('Commun', {
    variables: [
      { name: 'langue', value: 'fr-FR', description: 'Langue des réponses' },
      { name: 'delai', value: { type: 'number', data: '30' } },
      { name: 'cle_partenaire', secret: true },
    ],
  }),
  environmentItem('Local', { variables: [{ name: 'host', value: 'http://localhost:8080' }, { name: 'jeton', secret: true }] }),
  environmentItem('Recette', {
    extends: 'Commun',
    variables: [
      { name: 'host', value: 'https://recette.boutique.example' },
      { name: 'jeton', secret: true },
      { name: 'port', value: { type: 'number', data: '8443' } },
      { name: 'region', value: [{ title: 'Paris', selected: true, value: 'eu-west-3' }, { title: 'Francfort', value: 'eu-central-1' }] },
      { name: 'trace', value: 'oui', disabled: true },
    ],
  }),
  environmentItem('Démonstration', { color: '#A98BFF', variables: [{ name: 'host', value: 'https://demo.boutique.example' }] }),
  environmentItem('Production', { extends: ['Commun'], variables: [{ name: 'host', value: 'https://api.boutique.example' }, { name: 'jeton', secret: true }] }),
]

/** Les mêmes, abîmés : parent absent, boucle, valeur secrète écrite en clair, champ mal typé. */
const FAULTY = () => [
  environmentItem('Recette', {
    extends: ['Commun', 'Secours'],
    variables: [
      { name: 'host', value: 'https://recette.boutique.example', disabled: 'non' as unknown as boolean },
      { name: 'jeton', secret: true, value: 'rec-ecrit-en-clair' },
    ],
  }),
  environmentItem('Commun', { variables: [{ name: 'langue', value: 'fr-FR' }] }),
  environmentItem('Essais', { extends: 'Essais 2', variables: [] }),
  environmentItem('Essais 2', { extends: 'Essais', variables: [] }),
]

/** Requête dont chaque volet a une ligne mal typée. */
const FAULTY_REQUEST: RequestFile = {
  info: { name: 'Modifier un client', type: 'http' },
  http: {
    method: 'PUT',
    url: '{{host}}/clients?page=1',
    params: [{ name: 'page', value: '1', type: 'query', disabled: 'non' as unknown as boolean }],
    headers: [],
    body: { type: 'form-urlencoded', data: [{ name: 'remise', value: '15' }, { name: 'motif', value: 'x', disabled: 'non' as unknown as boolean }] },
    auth: 'inherit',
  },
}

/** Dossier dont le fichier porte des en-têtes, un mot de passe en clair et un réglage illisible. */
const FAULTY_FOLDER: ParentFile = {
  info: { name: 'Clients', type: 'folder', seq: 'premier' },
  request: {
    headers: [{ name: 'X-Service', value: 'clients', disabled: 'oui' as unknown as boolean }, { name: 'Authorization', value: 'Bearer ecrit-en-clair' }],
    auth: { type: 'basic', username: 'lectrice', password: 'mot-de-passe-en-clair' },
    settings: { http: { timeout: 'longtemps' as unknown as number } },
  },
}

export function inherited(): Array<FakeCollection> {
  const list = collections()
  list[0]!.environments = HEALTHY()
  const clients = list[0]!.item.children![0]!
  clients.value = {
    info: { name: 'Clients', type: 'folder' },
    request: {
      headers: [{ name: 'X-Service', value: 'clients' }, { name: 'X-Region', value: '{{region}}' }],
      auth: 'inherit',
      variables: [{ name: 'par_page', value: '50' }, { name: 'cle_clients', secret: true }],
      settings: { http: { timeout: 5000, followRedirects: false } },
    },
  }
  return list
}

export function faulty(): Array<FakeCollection> {
  const list = collections()
  list[0]!.environments = FAULTY()
  list[0]!.environment = 'environments/Commun.yml'
  const clients = list[0]!.item.children![0]!
  clients.value = FAULTY_FOLDER as Record<string, unknown>
  clients.children![2]!.value = FAULTY_REQUEST as Record<string, unknown>
  return list
}

/** État de la première collection, d'après `scenario`. */
export const STATES: Record<string, CollectionState> = {
  unreachable: { type: 'unreachable', failure: failure('store.unreachable') },
  absent: { type: 'unreachable', failure: failure('store.not_collection') },
  copied: {
    type: 'copied',
    original: '/media/disque-usb/projets/boutique',
    verified: false,
    candidates: ['/media/disque-usb/projets/boutique', '/home/moi/projets/anciens/boutique-avant-la-migration-de-novembre'],
  },
  cloned: { type: 'copied', original: '/home/moi/projets/boutique-revue', verified: true, candidates: [] },
  renewed: {
    type: 'renewed',
    secrets: [
      { name: 'jeton', scope: 'environment/Recette' },
      { name: 'jeton', scope: 'environment/Production' },
      { name: 'cle_clients', scope: 'folder/Clients' },
    ],
  },
}

/** Coffre au départ, d'après `vault`. `refused` : le trousseau répond au deuxième essai. */
export const VAULTS: Record<string, Vault> = {
  ready: { type: 'ready' },
  locked: { type: 'locked' },
  none: { type: 'unavailable', failure: failure('secrets.no_key'), canCreate: true },
  refused: { type: 'unavailable', failure: failure('secrets.keyring'), canCreate: false },
  damaged: { type: 'unavailable', failure: failure('secrets.damaged', { path: '/home/moi/.local/share/iamapi/coffre.bin' }), canCreate: false },
}

/** Seule phrase qui ouvre le coffre `locked`. */
export const PASSPHRASE = 'cheval agrafe batterie'
