import type { DocId, FileVariable, VariableTarget } from '../api'
import { failureOf } from '../api/failure'
import { spotsOf } from '../entries'
import { failureText, type Key, t } from '../i18n.svelte'
import type { Workspace } from './workspace.svelte'

/** Variable créée pour une valeur, et le niveau qui la déclare. */
export type Stored = { target: VariableTarget; name: string }

/** Champ qui reçoit une valeur à garder. */
export type Slot = {
  doc: DocId
  /** Repère du champ dans son document : la valeur s'y retrouve quand il revient à l'écran. */
  spot: string
  /** Nom du champ dans les messages. */
  label: string
  /** `again` : ce qu'il a rendu pour le début de cette même valeur, que l'on a continué à taper. */
  save: (value: string, again: Stored | null) => Promise<Stored | void>
  /** Faux : plus aucun champ ne montrera cette valeur. Absent : il revient toujours. */
  isWanted?: (spot: string) => boolean
  /** Vrai si le document porte aussi cette valeur : à la fermeture, Rust demande lui-même s'il faut la perdre. */
  isInDocument?: () => boolean
}

/** Repère de la valeur d'une variable secrète. `path` : niveau qui la déclare, `null` pour le document affiché. */
export const variableSpot = (path: VariableTarget, name: string) => `variable ${path} ${name}`

type Lines = ReadonlyArray<FileVariable>
/** Repère de chaque ligne du document affiché : deux peuvent porter le même nom, le temps d'une frappe au moins. */
export const lineSpots = (lines: Lines) => spotsOf(lines).map((spot) => variableSpot(null, spot))

/**
 * Le tableau change ses lignes : chaque valeur qui attend suit la sienne, et jamais une autre dont le nom passe par le même.
 * `moves` : nouveau rang de chaque ligne d'avant, `-1` si elle est retirée.
 */
export function followLines(ws: Workspace, doc: DocId, before: Lines, after: Lines, moves: ReadonlyArray<number>) {
  const [was, now] = [lineSpots(before), lineSpots(after)]
  /** Nouveau repère, vide si plus aucune ligne ne doit le reprendre. */
  const follow = (spot: string) => {
    const to = moves[was.indexOf(spot)] ?? -1
    if (to >= 0) return now[to]!
    // Ligne retirée : elle le retrouve si l'on annule, mais une autre qui prend son nom n'est pas elle.
    const taken = now.indexOf(spot)
    return taken >= 0 && moves.includes(taken) ? '' : spot
  }
  for (const held of ws.unstored) if (held.slot.doc === doc) held.slot = { ...held.slot, spot: follow(held.slot.spot) }
}

/** Valeur de ce champ : celle qui attendait déjà, s'il revient à l'écran. */
export function hold(ws: Workspace, slot: Slot): Held {
  const waiting = [...ws.unstored].find((held) => held.slot.doc === slot.doc && held.slot.spot === slot.spot)
  if (!waiting) return new Held(ws, slot)
  waiting.slot = slot
  return waiting
}

/**
 * Valeur tapée qui attend le coffre. Elle ne vit que dans la mémoire de la fenêtre, survit au champ qui l'a reçue, et se
 * range avant tout envoi, enregistrement ou fermeture de son document (docs/06, section 4).
 */
export class Held {
  slot: Slot
  value = $state<string | null>(null)
  failure = $state('')
  /** Ce que l'on a dit de la dernière valeur abandonnée. */
  dropped = ''
  #ws: Workspace
  #storing: Promise<boolean> | null = null
  #stored: Stored | null = null

  constructor(ws: Workspace, slot: Slot) {
    this.#ws = ws
    this.slot = slot
  }

  /** `null` : plus rien n'attend. */
  set(value: string | null) {
    this.failure = ''
    this.dropped = ''
    this.value = value
    if (!value) {
      this.#stored = null
      return void this.#ws.unstored.delete(this)
    }
    this.#ws.unstored.add(this)
    // Un onglet temporaire se remplace sans question : celui-ci a maintenant quelque chose à perdre.
    this.#ws.tabs.keep(this.slot.doc)
  }

  /** Vrai si rien n'attend plus. Un échec garde la valeur, et sa raison dans `failure`. */
  store = (): Promise<boolean> => {
    if (!this.value) return Promise.resolve(true)
    return (this.#storing ??= this.#store().finally(() => (this.#storing = null)))
  }

  async #store(): Promise<boolean> {
    try {
      // Tapée pendant que le coffre répondait, la suite remplace ce début : le document citerait sinon une valeur coupée.
      for (let sent: string | null = null; this.value && this.value !== sent; ) {
        sent = this.value
        const stored = await this.slot.save(sent, this.#stored)
        // Vidé entre-temps : ce que l'on tapera ensuite est un autre secret.
        this.#stored = (this.value && stored) || null
      }
    } catch (reason) {
      return this.#refuse(failureText(failureOf(reason)))
    }
    if (this.value) this.set(null)
    return true
  }

  /** Pourquoi la valeur attend encore. */
  get refusal() {
    return this.#tell('ui.secret.not_stored', this.failure)
  }

  #refuse(reason: string): boolean {
    // Champ vidé ou onglet fermé pendant l'attente.
    if (!this.value) return true
    const { spot, isWanted = () => true } = this.slot
    if (isWanted(spot)) {
      this.failure = reason
      return false
    }
    // La garder sans champ où la corriger bloquerait tous les gestes de son document, sans recours.
    this.set(null)
    this.dropped = this.#tell('ui.secret.dropped', reason)
    this.#ws.dialogs.fail(this.dropped)
    return true
  }

  #tell = (key: Key, reason: string) => t(key, { field: this.slot.label, name: this.#ws.documents.get(this.slot.doc)?.name ?? '', reason })
}
