// Collections et fichiers de données des essais de l'exécution en série.

import type { ParentFile, RequestFile } from '../index'
import { collections, type FakeCollection, folder, type Item, request } from './data'

export type DataRow = Record<string, string>

const people = (count: number): Array<DataRow> => Array.from({ length: count }, (_, i) => ({ nom: `Client ${i + 1}`, courriel: `client${i + 1}@exemple.example`, remise: String(i % 20) }))
export const DATA: Record<string, () => Array<DataRow>> = {
  // La deuxième ligne a un courriel que le serveur refuse.
  clients: () => [
    { nom: 'Fournil du Canal', courriel: 'bonjour@fournil.example', remise: '5' },
    { nom: 'Studio Mirabelle', courriel: 'studio.mirabelle', remise: '0' },
    { nom: 'Atelier des Tilleuls, « grossiste »', courriel: 'achats@tilleuls.example', remise: '12.5' },
  ],
  large: () => people(10_000),
  wide: () => people(8).map((row) => ({ ...row, ...Object.fromEntries(Array.from({ length: 37 }, (_, i) => [`colonne_au_nom_long_${i + 1}`, i % 5 ? String(i) : 'une valeur assez longue pour être coupée par la colonne qui la montre'])) })),
}

type More = { tags?: Array<string>; runtime?: object }
/** Étiquettes, vérifications et scripts d'un élément. */
function marked(item: Item, { tags, runtime }: More): Item {
  const { info, ...file } = item.value as RequestFile & ParentFile
  return { ...item, value: { info: { ...info, ...(tags && { tags }) }, ...file, ...(runtime && { runtime }) } }
}
const expects = (...lines: Array<[expression: string, operator: string, value: string]>) => ({ assertions: lines.map(([expression, operator, value]) => ({ expression, operator, value })) })
const script = (code: string, type = 'before-request') => ({ scripts: [{ type, code }] })

const LONG = 'Rapprocher les règlements reçus par virement avec les factures émises au trimestre précédent, avoirs compris'

const mixed = (): Array<Item> => [
  marked(
    folder('Clients', [
      marked(request('GET', 'Lister les clients', '{{host}}/clients?page=1&par_page=50'), { tags: ['smoke'], runtime: expects(['res.status', 'eq', '200'], ['res.body.total', 'eq', '3']) }),
      marked(request('POST', 'Créer un client', '{{host}}/clients', { nom: '{{nom}}', contact: { courriel: '{{courriel}}' }, magasin: '{{magasin}}' }), { tags: ['smoke', 'ecriture'], runtime: expects(['res.status', 'eq', '201'], ['res.body.statut', 'eq', 'actif']) }),
      request('PUT', 'Modifier un client', '{{host}}/clients/4182', { remise: 15 }),
    ]),
    { tags: ['clients'] },
  ),
  folder('Factures', [
    folder('Archives', [request('GET', 'Retrouver une archive', '{{host}}/archives/2019'), marked(request('GET', LONG, '{{host}}/factures?statut=emise'), { tags: ['lent'], runtime: expects(['res.status', 'eq', '200']) })]),
    marked(request('GET', 'Lister les factures', '{{host}}/factures?statut=emise'), { tags: ['smoke'] }),
    request('GET', 'Télécharger le PDF', '{{host}}/factures/F-2026-118/pdf'),
  ]),
  folder('Paiements', [
    marked(request('POST', 'Rembourser', '{{host}}/paiements/P-90412/remboursement', { montant: 49.9, devise: 'EUR' }), { tags: ['ecriture'], runtime: expects(['res.status', 'eq', '200'], ['res.body.statut', 'eq', 'refuse']) }),
    marked(request('GET', 'Attendre le virement', '{{host}}/paiements/P-90412'), { runtime: script('bru.runner.skipRequest()') }),
    request('GET', 'Joindre la banque', 'https://banque.invalid/etat'),
  ]),
]

/** Enchaînements : chaque dossier en montre un. */
const chained = (): Array<Item> => [
  folder('Saut', [
    marked(request('GET', 'Départ', '{{host}}/sante'), { runtime: script("bru.runner.setNextRequest('Arrivée')", 'after-response') }),
    request('GET', 'Contournée', '{{host}}/sante'),
    request('GET', 'Arrivée', '{{host}}/sante'),
  ]),
  folder('Impasse', [marked(request('GET', 'Vers nulle part', '{{host}}/sante'), { runtime: script("bru.runner.setNextRequest('Étape disparue')", 'after-response') }), request('GET', 'Jamais jouée', '{{host}}/sante')]),
  folder('Arrêt', [marked(request('GET', 'Dernière', '{{host}}/sante'), { runtime: script('bru.runner.stopExecution()', 'after-response') }), request('GET', 'Trop tard', '{{host}}/sante')]),
  folder('Tableaux', [
    request('GET', 'Lire les mesures', '{{host}}/sante'),
    { ...request('GET', 'Tableau de bord', ''), value: { info: { name: 'Tableau de bord', type: 'app' }, code: '<p>Inventé</p>' } },
    { ...request('GET', 'Outils communs', ''), value: { info: { name: 'Outils communs', type: 'script' }, script: 'exports.un = 1' } },
  ]),
  folder('Question', [request('GET', 'Demander un code', '{{host}}/sante?code={{?code}}'), request('GET', 'Le redire', '{{host}}/sante?code={{?code}}')]),
]

export function seriesCollections(options: URLSearchParams): Array<FakeCollection> {
  const [boutique, supervision] = collections() as [FakeCollection, FakeCollection]
  const count = options.get('count')
  const file = boutique.item.value as ParentFile
  file.request!.variables!.push({ name: 'nom', value: 'Atelier des Tilleuls' }, { name: 'courriel', value: 'achats@tilleuls.example' })
  boutique.item.children = count === null ? mixed() : [folder('Lot', Array.from({ length: Number(count) }, (_, i) => marked(request('GET', `Requête ${i + 1}`, `{{host}}/sante?rang=${i + 1}`), { runtime: i % 50 ? undefined : expects(['res.body.etat', 'eq', i % 100 ? 'ok' : 'panne']) })))]
  supervision.item.children = chained()
  return [boutique, supervision]
}
