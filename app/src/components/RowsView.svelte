<script lang="ts">
  import { untrack } from 'svelte'
  import type { Match, ResponseView } from '../lib/api'
  import { failureOf } from '../lib/api/failure'
  import { plural, t } from '../lib/i18n.svelte'
  import { type Reading, RowsViewer } from '../lib/rows'
  import { useWorkspace } from '../lib/state/context'

  /** `memory` : clé sous laquelle se retrouve la position de lecture. `onlost` : Rust ne garde plus cette vue. */
  type Props = { view: ResponseView; isColored: boolean; hasNumbers: boolean; match: Match | null; memory: string; onlost: () => void }
  let { view, isColored, hasNumbers, match, memory, onlost }: Props = $props()
  const ws = useWorkspace()
  let viewer: RowsViewer | undefined

  function mount(host: HTMLElement) {
    return untrack(() => {
      const key = memory
      viewer = new RowsViewer({
        host,
        source: ws.api,
        view,
        isColored,
        hasNumbers,
        label: view.whole ? t('ui.response.body') : t('ui.response.body_part'),
        start: (ws.kept.get(key) as Reading | undefined) ?? null,
        onFailure: (reason) => (failureOf(reason).code === 'ui.view_invalid' ? onlost() : void ws.attempt(Promise.reject(reason))),
        onFold: (lines) => ws.dialogs.announce(lines ? plural('ui.count.folded', lines) : t('ui.response.unfolded')),
      })
      return () => {
        if (viewer) ws.kept.set(key, viewer.destroy())
        viewer = undefined
      }
    })
  }

  $effect(() => {
    void viewer?.show(match)
  })
</script>

<div {@attach mount}></div>

<style>
  div { height: 100%; overflow: hidden }
  div:has(:global(.cm-content:focus-visible))::after { content: ''; position: absolute; inset: 0; z-index: 3; border: 2px solid var(--focus); pointer-events: none }
  div :global(.rows-scroller) { height: 100%; overflow: auto; position: relative }
  div :global(.rows-holder) { position: absolute; top: 0; left: 0; min-width: 100% }
  div :global(.fold) { display: grid; place-items: center; width: 24px; height: 20px; color: var(--text3); cursor: pointer }
  div :global(.fold svg) { width: 14px; height: 14px; fill: none; stroke: currentColor; stroke-width: 1.4; stroke-linecap: round; stroke-linejoin: round; transform: rotate(90deg); transition: transform var(--quick) }
  div :global(.fold.closed svg) { transform: none }
  div :global(.fold:hover) { color: var(--text) }
  div :global(.folded) { margin: 0 4px; padding: 1px 6px; border: 1px solid var(--edge-strong); border-radius: var(--r1); color: var(--text2); font-size: var(--t1); line-height: 1 }
</style>
