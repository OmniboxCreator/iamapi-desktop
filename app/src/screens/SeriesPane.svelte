<script lang="ts">
  import Banner from '../components/Banner.svelte'
  import BrowserWait from '../components/BrowserWait.svelte'
  import Button from '../components/Button.svelte'
  import Icon from '../components/Icon.svelte'
  import Keys from '../components/Keys.svelte'
  import Method from '../components/Method.svelte'
  import { environmentLook, paint } from '../lib/color'
  import { duration, failureText, number, plural, t } from '../lib/i18n.svelte'
  import type { SeriesView } from '../lib/series'
  import { keysOf } from '../lib/shortcuts'
  import { useWorkspace } from '../lib/state/context'
  import type { OpenDocument } from '../lib/state/documents.svelte'
  import { foldersOf, leaveEntry, saveReport, startSeries, stopLabel, tally, verdict, viewEntry } from '../lib/state/series.svelte'
  import ResponsePane from './ResponsePane.svelte'
  import ScriptResults from './ScriptResults.svelte'
  import SeriesEntries from './SeriesEntries.svelte'

  /** Bilan de la dernière série de ce document, à la place de la réponse ; et le détail d'une de ses requêtes. */
  let { doc, isFinding = $bindable() }: { doc: OpenDocument; isFinding: boolean } = $props()
  const ws = useWorkspace()
  const run = $derived(ws.series.of(doc.id).run)
  const viewed = $derived(run?.viewed ?? null)
  const folderOf = $derived(foldersOf(ws, doc))
  const isRunning = $derived(run?.isRunning ?? false)

  let elapsed = $state(0)
  $effect(() => {
    if (!run?.isRunning) return
    const { startedAt } = run
    const tick = () => (elapsed = startedAt === null ? 0 : Date.now() - startedAt)
    tick()
    const timer = setInterval(tick, 100)
    return () => clearInterval(timer)
  })

  const tone = $derived(!run || isRunning || run.isCancelled ? '' : run.summary?.success ? 'good' : 'bad')
  /** Pourquoi elle s'est arrêtée, et ce qui n'a pas joué. */
  const ending = $derived.by(() => {
    if (!run || run.isRunning) return ''
    const { summary, failure } = run
    if (failure) return failure.code === 'ui.cancelled' ? t('ui.series.nothing_left') : failureText(failure)
    const { stop, notRun } = summary!
    return [stop ? (stop.type === 'refused' ? failureText(stop.failure) : t(`ui.series.stop_${stop.type}`)) : '', notRun ? plural('ui.series.not_played', notRun) : ''].filter(Boolean).join(' ')
  })
  const VIEWS: Array<SeriesView> = ['all', 'failed', 'unchecked']
  const views = $derived(run ? VIEWS.map((id) => ({ id, count: run.lines(id).count })).filter(({ id, count }) => id !== 'unchecked' || count) : [])
</script>

{#snippet head()}
  {#if run && viewed}
    {const { entry } = $derived(viewed)}
    <div class="head">
      <Button icon="left" shortcut="cancel" onclick={() => leaveEntry(run)}>{t('ui.series.back')}</Button>
      <Method method={entry.method} />
      <span class="name" title={entry.name}>{entry.name}</span>
      {#if run.isRepeated}<span class="iteration">{t('ui.series.iteration', { count: number(entry.iteration + 1) })}</span>{/if}
      <span class="push"></span>
      <Button variant="quiet" onclick={() => ws.open(doc.collection!, entry.path, false)}>{t('ui.series.open_request')}</Button>
    </div>
  {/if}
{/snippet}

{#if viewed?.exchange}
  <ResponsePane {doc} exchange={viewed.exchange} {head} bind:isFinding />
{:else}
  <section class="pane" aria-label={t('ui.series.label')} aria-busy={isRunning} data-zone="response" tabindex="-1">
    {#if run && viewed}
      {@render head()}
      {const { entry, exchange } = $derived(viewed)}
      <div class="status">
        <span class={['code', { bad: entry.outcome === 'failed' }]}><Icon name={entry.outcome === 'failed' ? 'alert' : 'none'} />{entry.status ?? t(`ui.series.is_${entry.outcome}`)}</span>
      </div>
      {#if exchange === null}
        <div class="told">
          {#if entry.address}<p class="mono">{entry.address}</p>{/if}
          {#if entry.error}<p class="error"><Icon name="alert" /><span>{entry.error}</span></p>{/if}
          {#if entry.status !== null}<p>{t('ui.series.not_kept')}</p>{/if}
        </div>
        {#if entry.checks.length || entry.journal.length}<ScriptResults isAlone exchange={{ checks: entry.checks, journal: entry.journal, page: false, response: '' }} />{/if}
      {/if}
    {:else if run}
      <div class="status">
        <span class={['code', tone]}><Icon name={isRunning ? 'clock' : tone === 'good' ? 'check' : 'alert'} /><span class="cut">{isRunning ? t('ui.response.pending') : verdict(run)}</span></span>
        {#if run.environment}
          {const look = $derived(environmentLook(run.environment, ws.scheme))}
          <span class="origin" {@attach paint(look)}><Icon name={look.icon} /><span class="cut">{run.environment.name}</span></span>
        {/if}
        <span class="push measure">{isRunning ? t('ui.unit.seconds', { value: number(elapsed / 1000, 1) }) : run.summary ? duration(run.summary.duration) : ''}</span>
        {#if run.summary && run.done}<Button variant="quiet" aria-haspopup="dialog" onclick={() => saveReport(ws, doc)}>{t('ui.series.report')}</Button>{/if}
        <Button shortcut={isRunning ? 'cancel' : undefined} aria-disabled={run.isStopping && isRunning} onclick={(event) => event.detail < 2 && (isRunning ? ws.cancel(doc.id) : startSeries(ws, doc))}>{isRunning ? stopLabel(run) : t('ui.series.again')}</Button>
      </div>
      <div class={['track', run.counts.failed ? 'bad' : tone]} role="progressbar" aria-label={t('ui.series.label')} aria-valuemin="0" aria-valuemax={run.total} aria-valuenow={Math.min(run.done, run.total)}><i style:width="{run.total ? Math.min(100, (run.done / run.total) * 100) : 0}%"></i></div>
      {#if ending}<Banner icon="alert" tone={run.failure || run.summary?.stop?.type === 'refused' ? 'bad' : 'plain'}>{ending}</Banner>{/if}
      {#if run.summary?.unchecked}<Banner icon="alert">{plural('ui.series.unchecked', run.summary.unchecked)}</Banner>{/if}
      {#if run.isBrowsing}<div class="told"><BrowserWait send={run.send} /></div>{/if}
      {#if run.done || isRunning}
        <div class="bar">
          <span class="tally">{isRunning ? `${t('ui.series.progress', { done: number(run.done), total: number(Math.max(run.total, run.done)) })}${run.done ? `, ${tally(run.counts).join(', ')}` : ''}` : tally(run.counts).join(', ')}</span>
          {#if run.done}
            <span class="views" role="group" aria-label={t('ui.series.show')}>
              {#each views as { id, count } (id)}<Button variant="quiet" aria-pressed={run.view === id} onclick={() => run.show(id)}>{t(`ui.series.view_${id}`, { count: number(count) })}</Button>{/each}
            </span>
          {/if}
        </div>
      {/if}
      {#if run.lines(run.view).count}
        {#key run.send + run.view}<SeriesEntries {run} {folderOf} onpick={(entry) => viewEntry(ws, doc, run, entry)} />{/key}
      {:else if run.done}<div class="empty"><p>{t('ui.series.no_failed')}</p></div>{/if}
    {:else}
      <div class="status"><span class="none">{t('ui.series.none')}</span></div>
      <div class="empty">
        <p>{t('ui.series.will_show')}</p>
        <p><Keys keys={keysOf('send')} /> {t('ui.series.to_start')}</p>
      </div>
    {/if}
  </section>
{/if}

<style>
  .head { display: flex; align-items: center; flex: none; gap: var(--s3); min-height: 38px; padding: 0 var(--s3) 0 14px; border-bottom: 1px solid var(--rule); white-space: nowrap }
  .name { min-width: 0; overflow: hidden; text-overflow: ellipsis; font-weight: 600; unicode-bidi: isolate }
  .iteration { color: var(--text2); font-size: var(--t2) }
  .status { display: flex; align-items: center; flex: none; height: var(--bar); gap: var(--s3); padding: 0 var(--s3) 0 14px; white-space: nowrap; background: var(--bg3); border-bottom: 1px solid var(--rule) }
  .none { color: var(--text2) }
  .code { display: flex; align-items: center; gap: 6px; min-width: 0; font: 600 var(--t4)/1.2 var(--ui) }
  .code :global(svg) { stroke-width: 1.8 }
  .cut { min-width: 0; overflow: hidden; text-overflow: ellipsis }
  .origin { display: flex; align-items: center; min-width: 0; max-width: 200px; gap: 5px; height: 22px; padding: 0 8px 0 6px; border: 1px solid var(--env-line); border-radius: var(--r1); background: var(--env-tint); color: var(--env-text); font-size: var(--t2) }
  .measure { font: var(--t3)/1 var(--mono); color: var(--text) }
  .track { flex: none; height: 3px; background: var(--bg4) }
  .track i { display: block; height: 100%; background: var(--env-line) }
  .track.good i { background: var(--good) }
  .track.bad i { background: var(--bad) }
  .bar { display: flex; flex-wrap: wrap; align-items: center; gap: 0 var(--s4); flex: none; min-height: 34px; padding: 3px var(--s3) 3px 14px; border-bottom: 1px solid var(--rule); color: var(--text2) }
  .tally { color: var(--text); font-variant-numeric: tabular-nums }
  .views { display: flex; margin-left: auto }
  .views :global([aria-pressed='true']) { color: var(--text); border-radius: var(--r1) var(--r1) 0 0; box-shadow: inset 0 -2px 0 var(--env-line) }
  .told { display: grid; gap: var(--s3); flex: none; padding: var(--s4) 14px; color: var(--text2); overflow-wrap: anywhere }
  .told .mono { color: var(--text) }
  .error { display: flex; gap: 6px; color: var(--bad) }
  @container (max-width: 470px) { .origin :global(svg) { display: none } .head :global(kbd) { display: none } }
</style>
