import { search } from '@codemirror/search'
import type { Extension } from '@codemirror/state'
import type { EditorView, Panel, ViewUpdate } from '@codemirror/view'
import { mount, unmount } from 'svelte'
import EditorSearch from '../components/EditorSearch.svelte'

/** Recherche de l'éditeur, dans la même barre que celle de la réponse. */
export const searchPanel = (): Extension =>
  search({
    top: true,
    createPanel(view: EditorView): Panel {
      const dom = document.createElement('div')
      const bar = mount(EditorSearch, { target: dom, props: { view } })
      const field = () => dom.querySelector<HTMLInputElement>('[main-field]')
      return {
        dom,
        top: true,
        mount: () => (field()?.focus(), field()?.select()),
        update: (update: ViewUpdate) => bar.update(update),
        destroy: () => void unmount(bar),
      }
    },
  })
