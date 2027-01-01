<script lang="ts">
  import { untrack } from 'svelte'
  import Banner from '../components/Banner.svelte'
  import Button from '../components/Button.svelte'
  import Icon from '../components/Icon.svelte'
  import Keys from '../components/Keys.svelte'
  import { failureText, number, plural, t } from '../lib/i18n.svelte'
  import { ariaOf, keysOf } from '../lib/shortcuts'
  import { useWorkspace } from '../lib/state/context'
  import type { OpenDocument } from '../lib/state/documents.svelte'
  import { foldersOf, readItems, seriesLabel, startSeries, stopLabel } from '../lib/state/series.svelte'
  import SeriesItems from './SeriesItems.svelte'
  import SeriesOptions from './SeriesOptions.svelte'

  /** Ce qui jouera, dans quel ordre, et le bouton qui lance. Le reste est replié : un dossier se lance en un geste. */
  let { doc }: { doc: OpenDocument } = $props()
  const ws = useWorkspace()
  // Un volet garde son document : voir `RequestPane`.
  const series = untrack(() => ws.series.open(doc.id))
  const collection = $derived(ws.collectionOf(doc))
  const folderOf = $derived(foldersOf(ws, doc))
  const { shown, chosen } = $derived(series)
  const total = $derived(series.items?.length ?? 0)
  const isAll = $derived(shown.length > 0 && chosen.length === shown.length)
  /** Replié, il n'en nomme que les premiers. */
  const named = $derived(series.aside.slice(0, 3).join(', ') + (series.aside.length > 3 ? ', …' : ''))
  let isAsideOpen = $state(false)
  const isMuted = $derived(collection?.scripts === 'off' && chosen.some(({ scripted }) => scripted))

  // L'arbre relu : une requête a pu naître, disparaître ou changer de place.
  $effect(() => {
    void ws.trees.get(doc.collection ?? '')
    untrack(() => void readItems(ws, doc))
  })

  function clearFilter() {
    series.filter = { tags: [], without: [], testedOnly: false }
  }
  const allow = () => ws.attempt(ws.api.scriptsAllow({ collection: collection!.id, modules: false }))
</script>

<div class={['tools', { ordered: series.order }]}>
  <label class="all">
    <input type="checkbox" checked={isAll} indeterminate={chosen.length > 0 && !isAll} disabled={!shown.length} onchange={() => series.check(shown, !isAll)} />
    <span class="sr">{t('ui.series.all')}{series.items ? ', ' : ''}</span>
    {#if series.items}<span class="count">{chosen.length === total ? plural('ui.count.requests', total) : plural('ui.series.chosen', total, { chosen: number(chosen.length) })}</span>{/if}
  </label>
  {#if series.order}<Button variant="quiet" onclick={() => (series.order = null)}>{t('ui.series.reset_order')}</Button>{/if}
  <!-- Un seul bouton, qui garde le focus. Le second clic d'un double clic n'arrête pas ce que le premier lance. -->
  <button
    type="button"
    id="series-start"
    class={['send', { cancel: series.isRunning }]}
    aria-keyshortcuts={ariaOf(series.isRunning ? 'cancel' : 'send')}
    aria-disabled={series.isRunning && series.run!.isStopping}
    onclick={(event) => event.detail < 2 && (series.isRunning ? ws.cancel(doc.id) : startSeries(ws, doc))}
  >
    <span class="cut">{series.isRunning ? stopLabel(series.run!) : seriesLabel(ws)}</span> <Keys keys={keysOf(series.isRunning ? 'cancel' : 'send')} />
  </button>
</div>
<div class="body">
  {#if isMuted}
    <Banner icon="alert">
      {t('ui.series.scripts_off', { name: collection!.name })}
      {#snippet actions()}<Button onclick={allow}>{t('ui.series.scripts_allow')}</Button>{/snippet}
    </Banner>
  {/if}
  {#if series.unread}
    <div class="empty fill"><p>{failureText(series.unread)}</p><Button icon="retry" onclick={() => readItems(ws, doc)}>{t('ui.action.try_again')}</Button></div>
  {:else if shown.length}
    <SeriesItems {series} {folderOf} />
  {:else if series.items}
    <div class="empty fill">
      {#if total}<p>{t('ui.series.filtered_out')}</p><Button onclick={clearFilter}>{t('ui.series.clear_filter')}</Button>{:else}<p>{t('ui.series.empty')}</p>{/if}
    </div>
  {:else}<div class="fill"></div>{/if}
  {#if series.aside.length}
    <button type="button" class="aside" aria-expanded={isAsideOpen} aria-controls="series-aside" onclick={() => (isAsideOpen = !isAsideOpen)}><span class={['chevron', { down: isAsideOpen }]}><Icon name="right" small /></span><span class="cut">{plural('ui.series.aside', series.aside.length)} {#if !isAsideOpen}<span class="mono">{named}</span>{/if}</span></button>
    <ul id="series-aside" class="mono" hidden={!isAsideOpen}>{#each series.aside as path (path)}<li>{path}</li>{/each}</ul>
  {/if}
  <SeriesOptions {doc} {series} />
</div>

<style>
  .tools { height: 40px; gap: var(--s3); padding: 0 var(--s3) 0 14px }
  .all { display: flex; align-items: center; gap: var(--s3); min-width: 0; height: 100%; cursor: pointer }
  .count { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; color: var(--text) }
  /* Même bouton que « Envoyer ». */
  .send { display: flex; align-items: center; justify-content: center; gap: var(--s3); min-width: 132px; max-width: 60%; height: 28px; margin-left: auto; padding: 0 10px 0 12px; background: var(--env); color: var(--env-ink); border: 1px solid var(--env-line); border-radius: var(--r2); font-weight: 700 }
  .send :global(kbd) { color: inherit; border-color: currentColor }
  .send:hover { text-decoration: underline; text-underline-offset: 3px }
  .send:focus-visible { outline-offset: 2px }
  .cancel { background: var(--bg2); color: var(--text) }
  .cut { min-width: 0; overflow: hidden; text-overflow: ellipsis }
  /* Étroit, avec le bouton qui remet l'ordre : « Exécuter en production » se lit en entier, sa touche se lit dans le bilan. */
  @container (max-width: 500px) { .ordered .send :global(kbd) { display: none } }
  /* Petite fenêtre : la liste et les options gardent de quoi se lire, et l'ensemble défile sous le bouton. */
  .body { flex: 1; min-height: 0; display: flex; flex-direction: column; overflow: hidden auto }
  .fill { flex: 1 0 auto; min-height: 60px; align-content: start }
  .aside { display: flex; align-items: center; gap: 6px; flex: none; height: 28px; padding: 0 14px 0 10px; border-top: 1px solid var(--rule); color: var(--text2); font-size: var(--t2); text-align: left; white-space: nowrap }
  .aside:hover { background: var(--bg3) }
  .chevron { transition: transform var(--quick) }
  .chevron.down { transform: rotate(90deg) }
  ul { flex: none; max-height: 120px; margin: 0; padding: 0 14px var(--s3) 30px; overflow-y: auto; list-style: none; color: var(--text2); font-size: var(--t2); overflow-wrap: anywhere }
  ul[hidden] { display: none }
</style>
