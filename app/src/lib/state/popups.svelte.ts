// Menu et bulle : un seul de chaque à l'écran.

import type { Exchange } from '../api'
import type { Look } from '../color'
import type { IconName } from '../icons'

export type MenuItem = {
  id: string
  label: string
  /** Absent : une action. Sinon, un choix parmi d'autres. */
  checked?: boolean
  icon?: IconName
  method?: string
  look?: Look
  hint?: string
  /** Protégé : bouclier, et ce mot pour un lecteur d'écran. */
  guard?: string
  /** Intitulé d'un jeu de choix, quand le menu en a plusieurs. */
  group?: string
  keys?: Array<string>
  danger?: boolean
}
/** `back` : reçoit le focus à la fermeture, si `anchor` ne peut pas. */
export type MenuRequest = { anchor: HTMLElement; back?: HTMLElement; label: string; items: Array<MenuItem>; pick: (id: string) => unknown }
export type Tip = { anchor: DOMRect; key: string; isAbove?: boolean } & (
  | { kind: 'variable'; name: string }
  | { kind: 'timings'; exchange: Exchange }
  /** Texte entier de ce que l'écran coupe, ou rôle d'un bouton. */
  | { kind: 'text'; text: string }
  /** Passage que l'on vient de sélectionner à la souris. */
  | { kind: 'selection' }
)

export class Popups {
  menu = $state.raw<MenuRequest | null>(null)
  tip = $state.raw<Tip | null>(null)
  /** Ce que F2 ferait là où est le curseur : modifier la valeur d'une variable, ou nommer le passage sélectionné. */
  aim = $state<'edit' | 'extract' | null>(null)

  /** Deuxième appel sur le même bouton : referme. */
  open(request: MenuRequest) {
    this.tip = null
    this.menu = this.menu?.anchor === request.anchor ? null : request
  }

  show(tip: Tip | null) {
    if (this.menu) return
    if (this.tip?.key !== tip?.key) this.tip = tip
  }
}
