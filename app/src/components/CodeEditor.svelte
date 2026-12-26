<script lang="ts">
  import { defaultKeymap, history, historyField, historyKeymap, indentWithTab } from '@codemirror/commands'
  import { json } from '@codemirror/lang-json'
  import { bracketMatching } from '@codemirror/language'
  import { searchKeymap } from '@codemirror/search'
  import { Compartment, EditorState, type StateEffect } from '@codemirror/state'
  import { drawSelection, EditorView, highlightActiveLine, highlightActiveLineGutter, keymap, lineNumbers } from '@codemirror/view'
  import { untrack } from 'svelte'
  import type { Variable } from '../lib/api'
  import { common, difference, jsonLines, variableMarks, variablesChanged } from '../lib/editor'
  import { type Fault, faultMarks, placeOf, setFault } from '../lib/fault'
  import { t } from '../lib/i18n.svelte'
  import { searchPanel } from '../lib/search'
  import { useWorkspace } from '../lib/state/context'

  type Props = {
    text: string
    label: string
    language: 'json' | 'text'
    variables: ReadonlyMap<string, Variable> | null
    onchange: (text: string) => void
    /** Clé des annulations gardées tant que le document est ouvert. */
    memory: string
    fault?: Fault | null
    /** Identifiant de l'élément qui dit la faute. */
    faultId?: string
    onposition?: (line: number, column: number) => void
  }
  let { text, label, language, variables, onchange, memory, fault = null, faultId = '', onposition }: Props = $props()
  const ws = useWorkspace()
  const helpId = $props.id()
  const FIELDS = { history: historyField }
  /**
   * Au-delà, l'analyseur complet, qui travaille par tranches de 100 ms, se sent en tapant : la coloration ligne par ligne
   * s'arrête à ce qui se voit.
   */
  const LARGE = 200_000
  type Kept = { state: { doc: string }; scroll: StateEffect<unknown> }
  let view: EditorView | undefined
  let scroll: StateEffect<unknown> | undefined
  /** Dernier texte échangé : évite de relire tout l'éditeur à chaque frappe. */
  let known = untrack(() => text)
  const coloring = new Compartment()
  let isLarge = untrack(() => text.length > LARGE)
  const colors = () => (language !== 'json' ? [] : isLarge ? jsonLines : json())

  /** Va à une position, curseur compris. */
  export function goTo(place: Fault) {
    if (!view) return
    const { from } = placeOf(view.state.doc, place)
    view.dispatch({ selection: { anchor: from }, effects: EditorView.scrollIntoView(from, { y: 'center' }) })
    view.focus()
  }

  function extensions() {
    return [
      common(label),
      lineNumbers(),
      highlightActiveLine(),
      highlightActiveLineGutter(),
      history(),
      drawSelection(),
      bracketMatching(),
      searchPanel(),
      faultMarks,
      variableMarks(() => variables),
      coloring.of(colors()),
      EditorView.contentAttributes.of(() => ({ 'aria-autocomplete': 'list', 'aria-invalid': String(fault !== null), 'aria-describedby': fault && faultId ? `${faultId} ${helpId}` : helpId })),
      keymap.of([
        // Ctrl+Entrée envoie la requête, partout : l'éditeur ne doit pas la prendre.
        ...defaultKeymap.filter((binding) => binding.key !== 'Mod-Enter'),
        ...historyKeymap,
        ...searchKeymap,
        indentWithTab,
      ]),
      // Taper sur une sélection colorée : Chromium poserait un attribut `style` pour garder la couleur, que la CSP refuse.
      EditorView.domEventHandlers({
        beforeinput(event, target) {
          if (event.inputType !== 'insertText' || !event.data || target.state.selection.main.empty) return false
          target.dispatch(target.state.update(target.state.replaceSelection(event.data), { userEvent: 'input.type', scrollIntoView: true }))
          event.preventDefault()
          return true
        },
      }),
      EditorView.updateListener.of((update) => {
        if (update.docChanged) {
          known = update.state.doc.toString()
          if (!update.transactions.some((tr) => tr.isUserEvent('outside'))) onchange(known)
          // Après la mise à jour : la place du curseur ne se lit pas pendant.
          if (!update.view.composing && update.transactions.some((tr) => tr.isUserEvent('input') || tr.isUserEvent('delete'))) queueMicrotask(() => ws.completer.refresh(update.view.contentDOM))
        }
        if (update.selectionSet || update.docChanged || update.focusChanged) {
          const { head } = update.state.selection.main
          const line = update.state.doc.lineAt(head)
          onposition?.(update.view.hasFocus ? line.number : 0, head - line.from + 1)
        }
      }),
    ]
  }

  function mount(parent: HTMLElement) {
    untrack(() => {
      const kept = ws.kept.get(memory) as Kept | undefined
      const isSame = kept?.state.doc === text
      const config = { extensions: extensions() }
      const state = isSame ? EditorState.fromJSON(kept!.state, config, FIELDS) : EditorState.create({ ...config, doc: text })
      const editor = new EditorView({ parent, state, scrollTo: isSame ? kept!.scroll : undefined })
      // Retenu en défilant : à la fermeture, l'éditeur a déjà quitté la page.
      scroll = isSame ? kept!.scroll : editor.scrollSnapshot()
      editor.scrollDOM.addEventListener('scroll', () => (scroll = editor.scrollSnapshot()), { passive: true })
      view = editor
    })
    return () => {
      if (view && scroll) ws.kept.set(memory, { state: view.state.toJSON(FIELDS), scroll } satisfies Kept)
      view?.destroy()
      view = undefined
      onposition?.(0, 0)
    }
  }

  // Le texte a changé hors de l'éditeur : mise en forme, fichier relu, autre version choisie.
  $effect(() => {
    const change = text === known ? null : difference(known, text)
    if (change) view?.dispatch({ changes: change, userEvent: 'outside' })
  })
  $effect(() => {
    if (text.length > LARGE === isLarge) return
    isLarge = !isLarge
    view?.dispatch({ effects: coloring.reconfigure(colors()) })
  })
  $effect(() => {
    void variables
    view?.dispatch({ effects: variablesChanged.of(null) })
  })
  $effect(() => {
    view?.dispatch({ effects: setFault.of(fault) })
  })
</script>

<div class="editor" {@attach mount}></div>
<p class="sr" id={helpId}>{t('ui.editor.leave')}</p>

<style>
  .editor { height: 100% }
  .editor:has(:global(.cm-content:focus-visible))::after { content: ''; position: absolute; inset: 0; z-index: 3; border: 2px solid var(--focus); pointer-events: none }
</style>
