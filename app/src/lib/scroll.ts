import type { Workspace } from './state/workspace.svelte'

/** Retrouve le défilement d'un volet en revenant sur le même document et le même onglet. */
export const keepScroll = (ws: Workspace, key: string) => (pane: HTMLElement) => {
  pane.scrollTop = Number(ws.kept.get(`${key} scroll`) ?? 0)
  const save = () => ws.kept.set(`${key} scroll`, pane.scrollTop)
  pane.addEventListener('scroll', save, { passive: true })
  return () => pane.removeEventListener('scroll', save)
}
