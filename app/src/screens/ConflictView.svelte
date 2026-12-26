<script lang="ts">
  import { defaultKeymap } from '@codemirror/commands'
  import { MergeView } from '@codemirror/merge'
  import { EditorState } from '@codemirror/state'
  import { EditorView, highlightActiveLine, keymap, lineNumbers } from '@codemirror/view'
  import { untrack } from 'svelte'
  import Button from '../components/Button.svelte'
  import type { Comparison, Side } from '../lib/api'
  import { common } from '../lib/editor'
  import { failureText, t } from '../lib/i18n.svelte'
  import { useWorkspace } from '../lib/state/context'
  import type { OpenDocument } from '../lib/state/documents.svelte'

  let { doc }: { doc: OpenDocument } = $props()
  const ws = useWorkspace()
  let isRevealed = $state(false)
  let isWhole = $state(false)
  let comparison = $state.raw<Comparison | null>(null)
  let asked = 0

  // Une nouvelle version, de l'un ou de l'autre côté, se relit aussitôt : on choisirait sinon d'après une version dépassée.
  $effect(() => {
    void [doc.received, doc.confided]
    const reveal = isRevealed
    const mine = ++asked
    void ws.attempt(ws.api.docCompare({ doc: doc.id, reveal })).then((found) => {
      if (mine === asked && found) comparison = found
    })
  })
  const SIDES = ['a', 'b'] as const
  /** Où on lisait, rendu à la vue reconstruite : le focus irait sinon à l'adresse, avec ce que l'on tape. */
  let reading: { side?: (typeof SIDES)[number]; head: number; top: number } = { head: 0, top: 0 }
  const problem = (side: Side) => (side.type === 'gone' ? t('ui.conflict.gone') : side.type === 'unreadable' ? failureText(side.failure) : null)

  function show(parent: HTMLElement) {
    const { mine, disk } = comparison!
    // Repliées, elles ne s'ouvrent qu'à la souris : le bouton du titre les montre toutes.
    const folding = isWhole ? {} : { collapseUnchanged: { margin: 3, minSize: 6 } }
    return untrack(() => {
      const side = (text: string, label: string) => ({ doc: text, extensions: [common(label), lineNumbers(), highlightActiveLine(), EditorState.readOnly.of(true), EditorView.lineWrapping, keymap.of(defaultKeymap)] })
      const view = new MergeView({
        parent,
        a: side(disk.type === 'text' ? disk.text : '', t('ui.conflict.disk')),
        b: side(mine.type === 'text' ? mine.text : '', t('ui.conflict.mine')),
        ...folding,
      })
      const editor = reading.side && view[reading.side]
      editor?.dispatch({ selection: { anchor: Math.min(reading.head, editor.state.doc.length) } })
      editor?.focus()
      parent.scrollTop = reading.top
      return () => {
        // Par le document, pas par `hasFocus` : le fichier change le plus souvent pendant qu'une autre fenêtre est devant.
        const side = SIDES.find((name) => view[name].contentDOM === document.activeElement)
        reading = { side, head: side ? view[side].state.selection.main.head : 0, top: parent.scrollTop }
        view.destroy()
      }
    })
  }
</script>

<div class="view">
  <div class="titles">
    <h2>{t('ui.conflict.disk')}</h2>
    <h2>{t('ui.conflict.mine')}<Button variant="quiet" aria-pressed={isWhole} onclick={() => (isWhole = !isWhole)}>{t('ui.conflict.show_all')}</Button></h2>
  </div>
  {#if comparison}
    {const found = $derived(problem(comparison.disk) ?? problem(comparison.mine))}
    {#if found}
      <div class="empty">
        <p>{found}</p>
        {#if comparison.disk.type !== 'gone'}<Button onclick={() => (isRevealed = true)}>{t('ui.text.open')}</Button>{/if}
      </div>
    {:else}
      <div class="merge" {@attach show}></div>
    {/if}
  {/if}
</div>

<style>
  .view { flex: 1; min-height: 0; display: flex; flex-direction: column; background: var(--bg2) }
  .titles { display: grid; grid-template-columns: 1fr 1fr; flex: none; background: var(--bg3); border-bottom: 1px solid var(--rule) }
  h2 { display: flex; align-items: center; justify-content: space-between; height: 36px; padding: 0 var(--s3) 0 14px; font-size: var(--t3) }
  h2 :global(button) { height: 24px; font-weight: 400 }
  h2 :global([aria-pressed='true']) { background: var(--bg4); color: var(--text) }
  .merge { flex: 1; min-height: 0; overflow: auto }
  .merge :global(.cm-mergeViewEditor + .cm-mergeViewEditor) { border-left: 1px solid var(--edge) }
  .merge :global(.cm-changedLine) { background: var(--env-tint) !important }
  .merge :global(.cm-changedText) { background: none !important; color: var(--env-text); text-decoration: underline; text-underline-offset: 3px }
  .merge :global(.cm-deletedChunk) { background: var(--bad-tint) }
  .merge :global(.cm-changeGutter) { width: 3px; padding: 0 }
  .merge :global(.cm-changedLineGutter) { background: var(--env-line) !important }
  .merge :global(.cm-mergeViewEditor) { position: relative }
  .merge :global(.cm-mergeViewEditor:has(.cm-content:focus-visible))::after { content: ''; position: absolute; inset: 0; z-index: 3; border: 2px solid var(--focus); pointer-events: none }
  .merge :global(.cm-collapsedLines) { display: flex; align-items: center; gap: var(--s3); color: var(--text2); background: var(--bg3); border: 0; padding: 4px 14px }
  /* Le signe du composant, « ⦚ », manque dans les polices du système : deux chevrons dessinés. */
  .merge :global(.cm-collapsedLines::before), .merge :global(.cm-collapsedLines::after) { content: ''; width: 6px; height: 6px; margin: 0; border: solid currentColor; border-width: 1.4px 0 0 1.4px; transform: translateY(2px) rotate(45deg) }
  .merge :global(.cm-collapsedLines::after) { border-width: 0 1.4px 1.4px 0; transform: translateY(-2px) rotate(45deg) }
</style>
