// Fichiers que les requêtes joignent, pour le faux cœur : un petit disque, les accords donnés, et le corps qui en résulte.

import type { Body, Entry, FileText, RequestFile } from '../index'
import { bodyPlace, currentBody } from '../../body'
import { failure } from './text'

const HOME = '/home/moi'
const DATA = `${HOME}/.local/share/iamapi/`

export class Disk {
  /** Chemin réel et taille. Un test en retire ou en change par l'événement `fake-disk`. */
  readonly sizes = new Map([
    [`${HOME}/projets/boutique/pieces/devis-118.pdf`, 48_213],
    [`${HOME}/projets/boutique/pieces/photo façade.jpg`, 1_284_050],
    [`${HOME}/projets/boutique/pieces/notice.txt`, 1_902],
    [`${HOME}/projets/boutique/certs/client.crt`, 1_204],
    [`${HOME}/projets/boutique/.git/config`, 412],
    [`${HOME}/Images/enseigne.png`, 96_400],
    [`${DATA}coffre.bin`, 2_048],
  ])
  /** Fichiers acceptés un à un, par collection ; par document s'il n'en a pas. */
  readonly #allowed = new Map<string, Array<string>>()

  allowed = (owner: string) => this.#allowed.get(owner) ?? []
  allow(owner: string, path: string) {
    if (!this.allowed(owner).includes(path)) this.#allowed.set(owner, [...this.allowed(owner), path])
  }
  forget(owner: string, rank: number) {
    this.#allowed.set(owner, this.allowed(owner).toSpliced(rank, 1))
  }

  /** Mêmes refus, dans le même ordre, que `core/src/request/files.rs`. */
  size(root: string, owner: string, written: string, field: string | null): number {
    // Sans la vraie valeur, rien à contrôler : la variable figure déjà parmi celles qui manquent.
    if (written.includes('{{')) return 0
    const path = written.startsWith('/') ? written : `${root}/${written}`
    const size = this.sizes.get(path)
    if (size === undefined) throw failure('request.file_missing', { path: written }, field)
    if (path.startsWith(DATA)) throw failure('request.file_data', { path }, field)
    const isShared = path.startsWith(`${root}/`) && !path.slice(root.length).includes('/.')
    if (!isShared && !this.allowed(owner).includes(path)) throw failure('request.file_outside', { path }, field)
    return size
  }

  /** Écrit comme `filesPick` le rend : relatif à la collection si possible. */
  shown = (root: string, path: string) => (path.startsWith(`${root}/`) ? path.slice(root.length + 1) : path)
}

export type Sized = { size: number; contentType: string | null }
type Facts = { render: (text: string) => string; sizeOf: (path: string, field: string) => number }

const bytes = (text: string) => new TextEncoder().encode(text).length
const TYPES: Partial<Record<Body['type'], string>> = { json: 'application/json', xml: 'application/xml', text: 'text/plain', 'form-urlencoded': 'application/x-www-form-urlencoded' }
const active = <Row extends Entry>(rows: unknown) => (Array.isArray(rows) ? (rows as Array<Row | null>) : []).flatMap((row, i) => (row && row.disabled !== true ? [{ row, i }] : []))

/** Taille et type du corps, fichiers contrôlés. */
export function sized(file: RequestFile, { render, sizeOf }: Facts): Sized {
  const body = currentBody(file)
  const place = bodyPlace(file)
  const text = (value: FileText | undefined) => render(String(value ?? ''))
  if (body.type === 'none') return { size: 0, contentType: null }
  if (body.type === 'form-urlencoded') {
    const pairs = active(body.data).map(({ row }) => [text(row.name), text(row.value)])
    return { size: bytes(new URLSearchParams(pairs).toString()), contentType: TYPES[body.type]! }
  }
  if (body.type === 'multipart-form') {
    const parts = active(body.data).flatMap(({ row, i }) => {
      const head = 96 + bytes(text(row.name)) + bytes(text(row.contentType as FileText))
      const { type, value } = row as { type?: string; value?: unknown }
      if (type !== 'file') return [head + bytes([value].flat().map((one) => text(one as FileText)).join(','))]
      return [value ?? []].flat().map((path, j) => head + sizeOf(render(String(path)), `${place}/data/${i}/value/${j}`))
    })
    return { size: parts.reduce((sum, part) => sum + part, 0) + 46, contentType: 'multipart/form-data; boundary=----IamApi3f0c6a1e8b524d0e' }
  }
  if (body.type === 'file') {
    const at = (body.data ?? []).findIndex((entry) => entry.selected)
    const chosen = body.data?.[at]
    if (!chosen) return { size: 0, contentType: null }
    return { size: sizeOf(text(chosen.filePath), `${place}/data/${at}/filePath`), contentType: text(chosen.contentType) || 'application/octet-stream' }
  }
  return { size: bytes(text((body as { data?: FileText }).data)), contentType: TYPES[body.type] ?? null }
}
