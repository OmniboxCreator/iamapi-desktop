// Réponses du faux serveur, et leur découpage en rangées.

import type { BodyKind, Fold, Match, ResponseFormat, ResponseView, Row, RowPlace } from '../types'
import { jsonFault } from './json'
import { indentJson } from './text'

export type Answer = { status: number; reason: string; contentType: string; body: string; kind: BodyKind; size?: number; phases: [number, number, number, number, number, number] }

const json = (status: number, reason: string, value: unknown, phases: Answer['phases']): Answer => ({
  status,
  reason,
  contentType: 'application/json; charset=utf-8',
  body: JSON.stringify(value),
  kind: 'json',
  phases,
})

const CREATED = '2026-12-23T14:32:07+01:00'
const customer = (sent: object) => ({
  id: 4182,
  reference: 'CLI-2026-04182',
  statut: 'actif',
  ...sent,
  compte: { plafond: 2500, encours: 0, devise: 'EUR', echeance_jours: 30, bloque: false },
  consentements: [
    { objet: 'newsletter', accord: false, le: '2026-12-23' },
    { objet: 'partage_partenaires', accord: false, le: '2026-12-23' },
  ],
  livraison: { mode: 'coursier', delai_jours: 2, instructions: null, creneau: { debut: '08:30', fin: '12:00' } },
  tarif: { grille: 'pro-2026', prix_affiches: 'hors_taxes', paliers: [{ des: 500, remise: 15 }, { des: 2000, remise: 18 }] },
  historique: [
    { action: 'creation', le: CREATED, par: 'api' },
    { action: 'verification_adresse', le: CREATED, par: 'systeme' },
  ],
  cree_le: CREATED,
  cree_par: 'api',
  version: 1,
  liens: { soi: '/clients/4182', factures: '/clients/4182/factures', paiements: '/clients/4182/paiements' },
})

/** JSON de `megabytes` Mo, à 1 % près. `note` : celle de la deuxième mesure. */
function measures(megabytes: number, note: string | null): string {
  const line = (id: number) => `{"id":${id},"capteur":"serre-${id % 40}","valeur":${(id * 37) % 1000}.5,"unite":"°C","valide":${id % 7 !== 0},"note":${id === 1 ? JSON.stringify(note) : null}}`
  const wanted = megabytes * 1024 ** 2
  // Les rangs s'allongent d'un chiffre à chaque puissance de dix : deux passes suffisent à tomber juste.
  let count = Math.ceil(wanted / 90)
  for (let i = 0; i < 2; i++) count = Math.max(1, Math.round(wanted / (new TextEncoder().encode(line(Math.floor(count / 2))).length + 1)))
  return `{"total":${count},"mesures":[${Array.from({ length: count }, (_, id) => line(id)).join(',')}]}`
}

export function answer(method: string, address: string, body: string): Answer {
  const [path = '/', query = ''] = address.replace(/^\w+:\/\/[^/?]*/, '').split('?')
  const fault = body ? jsonFault(body) : null
  if (fault) return json(400, 'Bad Request', { erreur: 'json_invalide', message: 'Le corps reçu n’est pas du JSON valide.' }, [3, 7, 15, 1, 9, 2])
  const sent = body ? (JSON.parse(body) as { contact?: { courriel?: string }; montant?: number }) : {}
  if (path.endsWith('/pdf')) return { ...json(200, 'OK', null, [3, 9, 19, 1, 64, 22]), contentType: 'application/pdf', body: '', kind: 'binary', size: 49_356 }
  if (path === '/clients' && method === 'POST') {
    if (sent.contact && !/@[\w-]+\.\w+/.test(sent.contact.courriel ?? '')) {
      const details = [{ champ: 'contact.courriel', raison: 'adresse invalide', recu: sent.contact.courriel }]
      return json(422, 'Unprocessable Content', { erreur: 'validation', message: 'Un champ est refusé.', details }, [3, 7, 15, 1, 9, 2])
    }
    return json(201, 'Created', customer(sent), [4, 11, 23, 1, 41, 4])
  }
  if (path === '/clients') {
    const clients = [['Fournil du Canal', 5], ['Studio Mirabelle', 0], ['Atelier des Tilleuls', 12.5]].map(([nom, remise], i) => ({ id: 4180 + i, nom, type: 'professionnel', remise }))
    return json(200, 'OK', { total: 3, page: 1, clients }, [3, 9, 18, 1, 27, 3])
  }
  if (method === 'DELETE') return { ...json(204, 'No Content', null, [3, 10, 20, 1, 29, 0]), body: '', kind: 'empty', contentType: '' }
  if (path.startsWith('/factures')) return json(200, 'OK', { total: 2, factures: [{ numero: 'F-2026-118', montant: 184.5, statut: 'emise' }, { numero: 'F-2026-121', montant: 62, statut: 'emise' }] }, [3, 9, 19, 1, 33, 5])
  if (path.includes('/remboursement')) return json(200, 'OK', { paiement: 'P-90412', remboursement: 'R-3307', montant: sent.montant ?? 0, devise: 'EUR', statut: 'accepte' }, [3, 10, 21, 1, 112, 2])
  // Une seule longue ligne, comme bien des pages.
  if (path === '/accueil') return { ...json(200, 'OK', null, [3, 9, 19, 1, 64, 22]), contentType: 'text/html', kind: 'html', body: `<!doctype html><table>${'<tr><td>ligne<td>valeur'.repeat(6000)}</table>` }
  if (path.endsWith('/photo')) return { ...json(200, 'OK', null, [3, 9, 19, 1, 64, 22]), contentType: 'image/png', body: '', kind: 'image', size: 8_412 }
  if (path === '/mesures') {
    const wanted = new URLSearchParams(query)
    return { ...json(200, 'OK', null, [2, 6, 14, 1, 9, 60]), body: measures(Number(wanted.get('mo') ?? 1), wanted.get('note')) }
  }
  if (path.startsWith('/archives')) return json(404, 'Not Found', { erreur: 'introuvable', message: 'Cette archive n’existe pas.' }, [3, 9, 18, 1, 12, 1])
  if (path === '/sante') return json(200, 'OK', { etat: 'ok', base: 'ok', file: 'ok' }, [2, 6, 14, 1, 4, 1])
  return json(200, 'OK', { methode: method, chemin: path, recu: sent }, [5, 12, 24, 1, 38, 4])
}

const WHOLE_LIMIT = 100_000
const MATCH_LIMIT = 100_000

/** Réponse découpée en rangées. Les plis se referment d'après le retrait. */
export class View {
  readonly info: ResponseView
  #lines: Array<string>
  #rows: Array<Row>
  /** Longueur des rangées d'une ligne coupée. */
  #columns: number
  #found: { query: string; places: Array<{ line: number; start: number }> } | null = null

  constructor(id: string, body: string, kind: BodyKind, wanted: ResponseFormat, columns: number) {
    this.#columns = columns
    const fault = wanted === 'pretty' && kind === 'json' ? jsonFault(body) : null
    const isPretty = wanted === 'pretty' && kind === 'json' && !fault
    this.#lines = (isPretty ? indentJson(body) : body).split('\n')
    this.#rows = this.#lines.flatMap((text, i): Array<Row> => {
      if (isPretty || text.length <= WHOLE_LIMIT) return [{ text, line: i + 1, fold: isPretty && /[{[]$/.test(text) ? { type: 'open' } : null }]
      return (text.match(new RegExp(`.{1,${columns}}`, 'gs')) ?? ['']).map((part, j) => ({ text: part, line: j ? 0 : i + 1, fold: null }))
    })
    const whole = body.length <= WHOLE_LIMIT && this.#lines.every((line) => line.length <= WHOLE_LIMIT)
    this.info = { id, format: isPretty ? 'pretty' : 'raw', failure: fault, rows: this.#rows.length, whole, masked: false }
  }

  get text() {
    return this.#lines.join('\n')
  }

  /** Passage entre deux positions, lignes repliées comprises. */
  slice(from: RowPlace, to: RowPlace): string {
    const [first, last] = [this.#lineOf(from), this.#lineOf(to)]
    const lines = this.#lines.slice(first.line - 1, last.line)
    lines[lines.length - 1] = lines.at(-1)!.slice(0, last.start)
    lines[0] = lines[0]!.slice(first.start)
    return lines.join('\n')
  }

  /** Position dans le texte : une rangée de suite prolonge la ligne d'avant. */
  #lineOf({ row, start }: RowPlace): { line: number; start: number } {
    let first = row
    while (this.#rows[first]!.line === 0) first--
    return { line: this.#rows[first]!.line, start: (row - first) * this.#columns + start }
  }

  rows(from: number, count: number): Array<Row> {
    return this.#rows.slice(from, from + count)
  }

  fold(at: number): number {
    const row = this.#rows[at]
    if (!row?.fold) return this.#rows.length
    const [first, last] = this.#inside(row.line)
    if (row.fold.type === 'closed') {
      const hidden = this.#lines.slice(first - 1, last).map((text, i): Row => ({ text, line: first + i, fold: /[{[]$/.test(text) ? { type: 'open' } : null }))
      this.#rows = [...this.#rows.slice(0, at), { ...row, fold: { type: 'open' } }, ...hidden, ...this.#rows.slice(at + 1)]
    } else {
      const next = this.#rows.findIndex((other, i) => i > at && other.line > last)
      const fold: Fold = { type: 'closed', lines: last - first + 1 }
      this.#rows = [...this.#rows.slice(0, at), { ...row, fold }, ...this.#rows.slice(next < 0 ? this.#rows.length : next)]
    }
    return this.#rows.length
  }

  /** Première et dernière ligne cachées par le pli ouvert à `line`. */
  #inside(line: number): [number, number] {
    const indent = (text: string) => text.length - text.trimStart().length
    const outer = indent(this.#lines[line - 1]!)
    let end = line
    while (end < this.#lines.length && indent(this.#lines[end]!) > outer) end++
    return [line + 1, end]
  }

  search(query: string, index: number): Match | null {
    if (!query) return null
    if (this.#found?.query !== query) this.#found = { query, places: this.#places(query.toLowerCase()) }
    const { places } = this.#found
    if (!places.length) return null
    const rank = ((index % places.length) + places.length) % places.length
    const { line, start } = places[rank]!
    return { index: rank, total: places.length, capped: places.length >= MATCH_LIMIT, ...this.#place(line, start), length: query.length, rows: this.#rows.length }
  }

  #places(wanted: string) {
    const places: Array<{ line: number; start: number }> = []
    for (const [i, text] of this.#lines.entries()) {
      const plain = text.toLowerCase()
      for (let at = plain.indexOf(wanted); at >= 0; at = plain.indexOf(wanted, at + wanted.length)) {
        places.push({ line: i + 1, start: at })
        if (places.length >= MATCH_LIMIT) return places
      }
    }
    return places
  }

  /** Rangée d'une position, plis rouverts si besoin. */
  #place(line: number, start: number): { row: number; start: number } {
    for (;;) {
      const at = this.#rows.findLastIndex((row) => row.line > 0 && row.line <= line)
      const row = this.#rows[at]!
      if (row.line === line) {
        const skipped = this.#rows[at + 1]?.line === 0 ? Math.floor(start / this.#columns) : 0
        return { row: at + skipped, start: start - skipped * this.#columns }
      }
      this.fold(at)
    }
  }
}
