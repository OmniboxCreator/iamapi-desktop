<script lang="ts">
  import Button from '../components/Button.svelte'
  import Icon from '../components/Icon.svelte'
  import Tree from '../components/Tree.svelte'
  import { plural, t } from '../lib/i18n.svelte'
  import { useWorkspace } from '../lib/state/context'
  import { createCollection, openCollection } from '../lib/state/items'
  import RecentSends from './RecentSends.svelte'

  const ws = useWorkspace()
  let filter = $state('')
  let input: HTMLInputElement
  let tree: ReturnType<typeof Tree> | undefined = $state()

  function clear() {
    filter = ''
    input.focus()
  }

  function onkeydown(event: KeyboardEvent) {
    if (event.key === 'ArrowDown') tree?.focusFirstMatch()
    else if (event.key === 'Enter' && filter.trim() && !event.ctrlKey) tree?.openFirstMatch()
    else if (event.key === 'Escape' && filter) clear()
    else return
    event.preventDefault()
    event.stopPropagation()
  }

  /** Un arbre se lit encore : « 0 requête » serait faux, et rien ne le corrigerait. */
  const isReading = $derived(ws.readingTrees.size > 0 || ws.collections.some(({ state }) => state.type === 'loading'))
  /** Filtre tapé avant la fin de cette lecture : son compte se dit à l'arrivée. */
  let isUntold = $state(false)
  function tell() {
    isUntold = isReading
    // Le compte n'est lu qu'une fois l'arbre filtré.
    if (!isUntold) requestAnimationFrame(() => ws.dialogs.announce(plural('ui.count.requests', tree?.count() ?? 0)))
  }
  $effect(() => {
    if (isUntold && !isReading) tell()
  })
</script>

<nav aria-label={t('ui.tree.label')} data-zone="tree">
  <div class="filter">
    <label>
      <Icon name="search" /><span class="sr">{t('ui.tree.filter_label')}</span>
      <input bind:this={input} id="filter" type="text" bind:value={filter} placeholder={t('ui.tree.filter')} spellcheck="false" autocomplete="off" aria-keyshortcuts="/" {onkeydown} oninput={tell} />
      <kbd aria-hidden="true">/</kbd>
    </label>
    <Button
      variant="icon"
      icon="collapse"
      label={t('ui.tree.collapse')}
      onclick={() => {
        ws.layout.expanded.clear()
        ws.layout.changed()
      }}
    />
  </div>
  {#if !ws.collections.length}
    <div class="nothing"><p>{t('ui.tree.none')}</p><Button icon="open" shortcut="open" onclick={() => openCollection(ws)}>{t('ui.collection.open')}</Button><Button icon="plus" onclick={() => createCollection(ws)}>{t('ui.collection.create')}</Button></div>
  {:else}
    <Tree bind:this={tree} {filter} onclear={clear} />
    {#if filter.trim() && !isReading && tree?.count() === 0}
      <div class="nothing over"><p>{t('ui.tree.no_match', { filter })}</p><Button onclick={clear}>{t('ui.tree.clear_filter')}</Button></div>
    {/if}
  {/if}
  <RecentSends />
</nav>

<style>
  nav { grid-area: 3 / 1 / 4 / 2; position: relative; display: flex; flex-direction: column; min-width: 0; min-height: 0; background: var(--bg1); border-top: 1px solid var(--edge) }
  .filter { display: flex; align-items: center; gap: 2px; height: 46px; padding: 0 6px 0 var(--s4); flex: none }
  label { position: relative; flex: 1; min-width: 0; display: flex; align-items: center }
  label > :global(svg) { position: absolute; left: 8px; color: var(--text3); pointer-events: none }
  input { width: 100%; height: 32px; padding: 0 26px 0 28px; background: var(--bg0); border: 1px solid var(--edge-strong); border-radius: var(--r2) }
  kbd { position: absolute; right: 6px; pointer-events: none }
  input:focus + kbd { display: none }
  .nothing { padding: var(--s3) var(--s4); color: var(--text2); display: grid; gap: var(--s3); justify-items: start }
  .over { position: absolute; top: 46px; left: 0; right: 0 }
</style>
