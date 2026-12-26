// Onglets ouverts, sans leur contenu.

import type { CollectionId, DocId, RelPath, Session, Tab } from '../api'

export class Tabs {
  list = $state.raw<Array<Tab>>([])
  active = $state<DocId | null>(null)

  restore(session: Session) {
    this.list = session.tabs
    this.active = session.tabs.some((tab) => tab.doc === session.active) ? session.active : (session.tabs[0]?.doc ?? null)
  }

  has(doc: DocId) {
    return this.list.some((tab) => tab.doc === doc)
  }

  /** Collection, ou élément et tout ce qu'il contient : les onglets jamais lus en sont aussi. */
  inside(collection: CollectionId, path: RelPath = ''): Array<Tab> {
    return this.list.filter((tab) => tab.collection === collection && (!path || tab.path === path || Boolean(tab.path?.startsWith(`${path}/`))))
  }

  /** Ouvre après l'onglet actif. Rend l'onglet temporaire remplacé, que l'appelant doit fermer. */
  open(tab: Tab): DocId | null {
    if (this.has(tab.doc)) {
      this.active = tab.doc
      if (!tab.temporary) this.keep(tab.doc)
      return null
    }
    const replaced = tab.temporary ? this.list.findIndex((other) => other.temporary) : -1
    if (replaced >= 0) {
      const old = this.list[replaced]!.doc
      this.list = this.list.with(replaced, tab)
      this.active = tab.doc
      return old
    }
    const at = this.list.findIndex((other) => other.doc === this.active)
    this.list = this.list.toSpliced(at < 0 ? this.list.length : at + 1, 0, tab)
    this.active = tab.doc
    return null
  }

  /** Ajoute sans changer d'onglet : une ouverture arrivée trop tard ne prend pas la place de ce qui est à l'écran. */
  openBehind(tab: Tab) {
    if (!this.has(tab.doc)) this.list = [...this.list, { ...tab, temporary: false }]
  }

  /** Ce que l'onglet répète du document, pour le peindre avant de lire le fichier. */
  describe(now: Omit<Tab, 'temporary'>) {
    const at = this.list.findIndex((tab) => tab.doc === now.doc)
    const tab = this.list[at]
    const isNews = tab && (['name', 'method', 'collection', 'path'] as const).some((field) => tab[field] !== now[field])
    if (isNews) this.list = this.list.with(at, { ...tab, ...now })
  }

  /** Un onglet modifié, ou ouvert d'un double clic, n'est plus remplacé. */
  keep(doc: DocId) {
    const at = this.list.findIndex((tab) => tab.doc === doc)
    const tab = this.list[at]
    if (tab?.temporary) this.list = this.list.with(at, { ...tab, temporary: false })
  }

  close(doc: DocId) {
    const at = this.list.findIndex((tab) => tab.doc === doc)
    if (at < 0) return
    this.list = this.list.toSpliced(at, 1)
    if (this.active === doc) this.active = this.list[Math.min(at, this.list.length - 1)]?.doc ?? null
  }
}
