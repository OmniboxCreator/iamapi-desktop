// Variables secrètes d'un brouillon, dans le faux cœur. Mêmes règles que `document/renames.rs` : la valeur d'une ligne renommée la suit
// à l'enregistrement, et une valeur saisie avant n'écrase celle d'aucune autre ligne.

import { rekeyed } from '../../entries'
import { employedAt } from '../../variables'
import type { Entry, FileVariable } from '../index'

const nameOf = (line: FileVariable) => String(line.name ?? '')
/** Valeur rangée à part jusqu'à l'enregistrement. */
export const isApart = (name: string) => name.startsWith('$')
let count = 0
const apart = () => `$${++count}`

/** Noms sous lesquels le coffre a la valeur d'une ligne : celui du dernier enregistrement, et celui d'une valeur saisie depuis. */
type Source = { saved: string; typed: string }
const NONE: Source = { saved: '', typed: '' }
const current = ({ saved, typed }: Source) => typed || saved
type Move = { from: string; to: string }

export class DraftLines {
  #list: Array<FileVariable>
  #sources: Array<Source>
  /** Rangées avant que leur ligne ne soit déclarée. */
  #coming: Array<Move> = []

  constructor(list: Array<FileVariable>) {
    this.#list = list
    this.#sources = list.map((line) => ({ saved: line.secret ? nameOf(line) : '', typed: '' }))
  }

  follow(list: Array<FileVariable>) {
    this.#sources = rekeyed(this.#list as Array<Entry>, this.#sources, list as Array<Entry>, () => NONE)
    this.#list = list
    for (const [at, line] of list.entries()) if (line.secret && !current(this.#sources[at]!)) this.#sources[at] = this.#arrived(nameOf(line))
  }

  #arrived(name: string): Source {
    const coming = this.#coming.find(({ to }) => to === name)
    this.#coming = this.#coming.filter((one) => one !== coming)
    return coming ? { saved: '', typed: coming.from } : { saved: this.#isLeft(name) ? '' : name, typed: '' }
  }

  /** La valeur que le coffre a sous ce nom est à une ligne qui ne le porte plus. */
  #isLeft = (name: string) => this.#sources.some(({ saved }, at) => saved === name && nameOf(this.#list[at]!) !== name)

  sourceOf(name: string): string {
    const source = this.#sources[employedAt(this.#list, name)]
    return (source && current(source)) || (this.#isLeft(name) ? '' : name)
  }

  /** Où ranger une valeur saisie pour cette variable, déclarée ou qui va l'être. */
  place(name: string): string {
    const at = this.#list.findIndex((line) => nameOf(line) === name)
    const source = this.#sources[at] ?? NONE
    if (source.typed || source.saved === name) return current(source)
    if (!source.saved && !this.#isLeft(name)) return name
    const typed = apart()
    if (at < 0) this.#coming.push({ from: typed, to: name })
    else this.#sources[at] = { ...source, typed }
    return typed
  }

  /** Noms qu'une valeur doit quitter, et prendre, sauf si une autre ligne les porte. */
  get moves(): Array<Move> {
    const lines = this.#list.flatMap((line, at) => (line.secret ? [{ from: current(this.#sources[at]!), to: nameOf(line) }] : []))
    const isHome = (name: string) => lines.some(({ from, to }) => from === to && to === name)
    return lines.filter(({ from, to }) => from && to && from !== to && !isHome(from) && !isHome(to))
  }

  /** Revenu à ce que dit le fichier : une valeur saisie reste à la variable qui a retrouvé son nom, ou qui est déclarée de nouveau. */
  get undone(): Array<Move> {
    return this.#list.flatMap((line, at) => {
      const [{ saved, typed }, name] = [this.#sources[at]!, nameOf(line)]
      return typed && (saved ? saved === name : !this.#isLeft(name)) ? [{ from: typed, to: name }] : []
    })
  }
}
