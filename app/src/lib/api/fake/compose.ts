// Situations des écrans qui composent une requête : fichiers joints, OAuth 2.0, proxy de la collection, 1 000 variables.

import type { EnvironmentFile, OAuth2, ParentFile, RequestFile } from '../index'
import { collections, type FakeCollection, type Item } from './data'

const requestAt = (list: Array<FakeCollection>, folder: number, rank: number) => list[0]!.item.children![folder]!.children![rank]!
const withHttp = (item: Item, http: RequestFile['http']) => (item.value = { ...item.value, http: { ...(item.value as RequestFile).http, ...http } })

/** Un formulaire de fichiers, et un fichier envoyé tel quel. */
export function joining(): Array<FakeCollection> {
  const list = collections()
  withHttp(requestAt(list, 0, 1), {
    headers: [{ name: 'Accept', value: 'application/json' }],
    body: {
      type: 'multipart-form',
      data: [
        { name: 'legende', type: 'text', value: 'Façade, {{magasin}}' },
        { name: 'client', type: 'text', value: '{"id": 4182}', contentType: 'application/json' },
        { name: 'photo', type: 'file', value: ['pieces/photo façade.jpg'] },
        { name: 'annexes', type: 'file', value: ['pieces/devis-118.pdf', 'pieces/notice.txt'] },
        { name: 'brouillon', type: 'text', value: 'oui', disabled: true },
      ],
    },
  })
  withHttp(requestAt(list, 2, 0), {
    headers: [],
    body: {
      type: 'file',
      data: [
        { filePath: 'pieces/devis-118.pdf', contentType: 'application/pdf', selected: true },
        { filePath: 'pieces/notice.txt', contentType: 'text/plain', selected: false },
      ],
    },
  })
  return list
}

const CLIENT: OAuth2 = {
  type: 'oauth2',
  flow: 'client_credentials',
  accessTokenUrl: '{{sso}}/jeton',
  credentials: { clientId: 'boutique', clientSecret: '{{secret_client}}', placement: 'basic_auth_header' },
  scope: 'clients.lire clients.ecrire',
  tokenConfig: { placement: { header: 'Bearer' } },
}
const CODE: OAuth2 = {
  type: 'oauth2',
  flow: 'authorization_code',
  authorizationUrl: '{{sso}}/autoriser',
  accessTokenUrl: '{{sso}}/jeton',
  callbackUrl: 'http://127.0.0.1:8990/retour',
  credentials: { clientId: 'boutique' },
  scope: 'openid paiements',
  pkce: {},
}

/** Collection qui s'identifie par OAuth 2.0 ; un paiement demande l'accord de l'utilisateur ; un dossier emploie AWS. */
export function authorized(): Array<FakeCollection> {
  const list = collections()
  const { item, environments } = list[0]!
  const file = item.value as ParentFile
  item.value = { ...file, request: { ...file.request, auth: CLIENT, variables: [...file.request!.variables!, { name: 'sso', value: 'https://sso.boutique.example' }] } }
  for (const environment of environments) environment.value = { ...environment.value, variables: [...(environment.value as EnvironmentFile).variables!, { name: 'secret_client', secret: true }] }
  withHttp(requestAt(list, 2, 0), { auth: CODE })
  // Un collègue a coupé PKCE.
  withHttp(requestAt(list, 0, 3), { auth: { ...CODE, pkce: { disabled: true } } })
  const invoices = item.children![1]!
  Object.assign(invoices, { isBare: false, value: { ...invoices.value, request: { auth: { type: 'hawk', id: 'exemple' } } } })
  return list
}

/** Environnement de 1 000 variables (D-PERF-04). */
export function crowded(): Array<FakeCollection> {
  const list = collections()
  const environment = list[0]!.environments[1]!
  const variables = Array.from({ length: 1000 }, (_, i) => ({ name: `service_${String(i).padStart(3, '0')}`, value: `https://service-${i}.boutique.example/v${i % 9}` }))
  environment.value = { ...environment.value, variables: [...(environment.value as EnvironmentFile).variables!, ...variables] }
  return list
}

/** `hôte:port`, `{{…}}` compris : proxy écrit par la première collection. */
export function throughProxy(list: Array<FakeCollection>, written: string, account: string | null) {
  const [, hostname, port] = written.match(/^(.*?)(?::(\d+))?$/)!
  const { item } = list[0]!
  item.value = { ...item.value, config: { proxy: { inherit: false, config: { protocol: 'http', hostname, ...(port && { port: Number(port) }), ...(account && { auth: { username: account, disabled: true } }) } } } }
}
