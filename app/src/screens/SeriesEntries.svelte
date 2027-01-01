<script lang="ts">
  import { onMount, untrack } from 'svelte'
  import Icon from '../components/Icon.svelte'
  import Method from '../components/Method.svelte'
  import type { RelPath, SeriesEntry, SeriesOutcome } from '../lib/api'
  import type { IconName } from '../lib/icons'
  import { duration, number, t } from '../lib/i18n.svelte'
  import { heightOf, isUnchecked, LINE } from '../lib/series'
  import { reasonOf, type SeriesRun } from '../lib/state/series.svelte'

  /** Une ligne par requête jouée, dont seules les visibles sont dessinées. Un échec dit pourquoi sur la sienne. */
  let { run, folderOf, onpick }: { run: SeriesRun; folderOf: (path: RelPath) => string; onpick: (entry: SeriesEntry) => void } = $props()
  const OVERSCAN = 8
  let scroller: HTMLElement
  let scrollTop = $state(untrack(() => run.scrollTop))
  let height = $state(0)

  const lines = $derived(run.lines(run.view))
  const active = $derived.by(() => Math.max(0, lines.source.list.findIndex(({ entry }) => entry === run.active)))
  const rendered = $derived.by(() => {
    const { source, count } = lines
    const [first, last] = [Math.max(0, source.at(scrollTop) - OVERSCAN), Math.min(count, source.at(scrollTop + height) + 1 + OVERSCAN)]
    const part = source.list.slice(first, last).map((line, i) => ({ ...line, index: first + i }))
    // La ligne choisie reste dans la page : un lecteur d'écran la suit par son identifiant.
    if (count && (active < first || active >= last)) part.push({ ...source.list[active]!, index: active })
    return part
  })
  const LOOKS: Record<SeriesOutcome, IconName> = { passed: 'check', failed: 'close', skipped: 'right', notRun: 'none' }

  onMount(() => {
    scroller.scrollTop = run.scrollTop
  })
  // Finie pendant que l'on regardait ailleurs, elle se lit d'où l'on était.
  untrack(() => (run.isAtEnd &&= run.isRunning))
  $effect(() => {
    const { height: total } = lines
    if (run.isAtEnd && total) scroller.scrollTop = total
  })
  /** Peut encore arriver une image après que la liste a laissé la place au détail : `scroller` est alors vide. */
  function onscroll({ currentTarget: list }: Event & { currentTarget: HTMLElement }) {
    if (!list.isConnected) return
    scrollTop = run.scrollTop = list.scrollTop
    run.isAtEnd = list.scrollTop + list.clientHeight >= list.scrollHeight - LINE.plain
  }

  function choose(index: number) {
    const { source, count } = lines
    const line = source.list[Math.min(count - 1, Math.max(0, index))]!
    run.active = line.entry
    const end = line.top + heightOf(line.entry)
    if (line.top < scroller.scrollTop) scroller.scrollTop = line.top
    else if (end > scroller.scrollTop + height) scroller.scrollTop = end - height
  }
  function onkeydown(event: KeyboardEvent) {
    if (event.ctrlKey || event.altKey || !lines.count) return
    const page = Math.max(1, Math.floor(height / LINE.told))
    const to = { ArrowDown: active + 1, ArrowUp: active - 1, PageDown: active + page, PageUp: active - page, Home: 0, End: lines.count - 1 }[event.key]
    if (event.key === 'Enter' && !event.repeat) onpick(lines.source.list[active]!.entry)
    else if (to !== undefined) choose(to)
    else return
    event.preventDefault()
  }
</script>

<div
  class="scroller"
  id="series-entries"
  role="listbox"
  aria-label={t('ui.series.entries')}
  aria-activedescendant={lines.count ? `series-entry-${active}` : undefined}
  tabindex="0"
  bind:this={scroller}
  bind:clientHeight={height}
  {onscroll}
  {onkeydown}
>
  <div class="rows" role="presentation" style:height="{lines.height}px">
    {#each rendered as { entry, top, index } (index)}
      {const folder = $derived(folderOf(entry.path))}
      {const reason = $derived(reasonOf(entry))}
      {const isWarning = $derived(isUnchecked(entry))}
      <!-- svelte-ignore a11y_click_events_have_key_events (clavier géré par la liste) -->
      <div role="option" id="series-entry-{index}" tabindex="-1" aria-selected={entry === run.active} aria-setsize={lines.count} aria-posinset={index + 1} class={['row', entry.outcome, { warning: isWarning, repeated: run.isRepeated, here: index === active }]} style:transform="translateY({top}px)" style:height="{heightOf(entry)}px" onclick={() => onpick(entry)}>
        <span class="mark"><Icon name={isWarning ? 'alert' : LOOKS[entry.outcome]} small /><span class="sr">{t(`ui.series.is_${entry.outcome}`)}, </span></span>
        {#if run.isRepeated}<span class="iteration" title={t('ui.series.iteration', { count: number(entry.iteration + 1) })}><span class="sr">{t('ui.series.iteration', { count: number(entry.iteration + 1) })}, </span><span aria-hidden="true">{entry.iteration + 1}</span></span>{/if}
        <span class="method"><Method method={entry.method} /></span>
        <span class="what"><span class="name" title={entry.name}>{entry.name}</span>{#if folder}<span class="folder"><span class="sr">, </span>{folder}</span>{/if}</span>
        <span class={['status', { refused: entry.outcome === 'failed' && (entry.status ?? 0) >= 400 }]}>{#if entry.status !== null}<span class="sr">, </span>{entry.status}{/if}</span>
        <span class="time">{#if entry.status !== null}<span class="sr">, </span>{duration(entry.duration)}{/if}</span>
        {#if reason}<span class="why" title={reason}><span class="sr">, </span>{reason}</span>{/if}
      </div>
    {/each}
  </div>
</div>

<style>
  .scroller { flex: 1; min-height: 0; overflow: auto; contain: strict }
  .rows { position: relative }
  .row { position: absolute; top: 0; left: 0; right: 0; display: grid; grid-template: 28px 18px / 14px 46px minmax(0, 1fr) auto 62px; column-gap: var(--s3); align-items: center; padding: 0 14px; white-space: nowrap; cursor: pointer; border-bottom: 1px solid var(--rule) }
  .row.repeated { grid-template-columns: 14px auto 46px minmax(0, 1fr) auto 62px }
  .row:hover { background: var(--bg3) }
  .row[aria-selected='true'] { box-shadow: inset 3px 0 0 var(--env-line) }
  .scroller:focus-visible .here { background: var(--bg4) }
  .mark { color: var(--good) }
  .failed .mark, .refused { color: var(--bad) }
  .warning :is(.mark, .status, .why) { color: var(--warn) }
  .skipped .mark, .notRun .mark { color: var(--text3) }
  :is(.skipped, .notRun) .name { color: var(--text2) }
  .iteration { min-width: 18px; text-align: right; font: var(--t1)/1 var(--mono); color: var(--text3) }
  .method { display: flex }
  .what { display: flex; align-items: baseline; gap: var(--s3); min-width: 0 }
  .name, .folder { min-width: 0; overflow: hidden; text-overflow: ellipsis; unicode-bidi: isolate }
  .name { flex: 0 1 auto }
  .folder { flex: 0 1000 auto; color: var(--text3); font-size: var(--t2) }
  .status { font: 600 var(--t3)/1 var(--mono) }
  .time { text-align: right; font: var(--t2)/1 var(--mono); color: var(--text2) }
  .why { grid-area: 2 / -4 / 3 / -1; align-self: start; min-width: 0; overflow: hidden; text-overflow: ellipsis; color: var(--bad); font-size: var(--t2); line-height: 16px; unicode-bidi: isolate }
</style>
