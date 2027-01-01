<script lang="ts">
  import { tick } from 'svelte'
  import Button from '../components/Button.svelte'
  import Icon from '../components/Icon.svelte'
  import type { Key } from '../lib/i18n.svelte'
  import { duration, failureText, number, plural, t } from '../lib/i18n.svelte'
  import { type SeriesNumber, wholeOf } from '../lib/series'
  import { useWorkspace } from '../lib/state/context'
  import type { OpenDocument } from '../lib/state/documents.svelte'
  import { type DocumentSeries, forgetData, limitText, pickData } from '../lib/state/series.svelte'
  import ScriptPermission from './ScriptPermission.svelte'

  /** Ce que l'on ne règle pas à chaque fois. Repliées, ce qu'elles changent se lit quand même. */
  let { doc, series }: { doc: OpenDocument; series: DocumentSeries } = $props()
  const ws = useWorkspace()
  let picker: HTMLButtonElement | undefined = $state()

  const recap = $derived.by(() => {
    const { data, numbers, filter } = series
    const [iterations, delay, lanes] = [data ? data.rows : wholeOf('iterations', numbers.iterations), wholeOf('delay', numbers.delay), wholeOf('lanes', numbers.lanes)]
    return [
      ...(filter.tags.length || filter.without.length || filter.testedOnly ? [t('ui.series.recap_filter')] : []),
      ...(data ? [data.name] : []),
      ...(iterations && iterations > 1 ? [t('ui.series.recap_iterations', { count: number(iterations) })] : []),
      ...(delay ? [t('ui.series.recap_delay', { time: duration(delay) })] : []),
      ...(lanes && lanes > 1 ? [t('ui.series.recap_lanes', { count: lanes })] : []),
      ...(series.bail ? [t('ui.series.recap_bail')] : []),
      ...(series.failOnStatus ? [t('ui.series.recap_status')] : []),
      ...(ws.playsScripts(doc) ? [] : [t('ui.series.recap_muted')]),
    ].join(', ')
  })

  /** Le bouton du fichier retiré disparaît : le focus passe à celui qui en choisit un autre. */
  async function forget() {
    await forgetData(ws, doc)
    await tick()
    picker?.focus()
  }
</script>

{#snippet whole(name: SeriesNumber, unit?: string)}
  {const isWrong = $derived(wholeOf(name, series.numbers[name]) === null)}
  <span class="line">
    <span class="box"><input id="series-{name}" class="mono" inputmode="numeric" autocomplete="off" bind:value={series.numbers[name]} aria-invalid={isWrong || undefined} aria-describedby={isWrong ? `series-${name}-limits` : undefined} /></span>
    {#if unit}<span class="unit">{unit}</span>{/if}
  </span>
  {#if isWrong}<p class="note bad" id="series-{name}-limits"><Icon name="alert" small />{limitText(name)}</p>{/if}
{/snippet}

{#snippet tags(list: 'tags' | 'without', label: Key)}
  <dt id="series-{list}">{t(label)}</dt>
  <dd>
    <div class="line" role="group" aria-labelledby="series-{list}">
      {#each series.tags as tag (tag)}<Button aria-pressed={series.filter[list].includes(tag)} onclick={() => series.toggleTag(tag, list)}>{tag}</Button>{/each}
    </div>
  </dd>
{/snippet}

<section aria-label={t('ui.series.options')} class={{ open: series.isOpen }}>
  <button type="button" class="fold" aria-expanded={series.isOpen} aria-controls="series-options" onclick={() => (series.isOpen = !series.isOpen)}><span class={['chevron', { down: series.isOpen }]}><Icon name="right" /></span><span class="title">{t('ui.series.options')}</span>{#if recap}<span class="recap">{recap}</span>{/if}</button>
  <div class="scroll" id="series-options" hidden={!series.isOpen}>
    <dl class="settings">
      <dt><label for="series-iterations">{t('ui.series.iterations')}</label></dt>
      <dd>{#if series.data}<p class="told">{plural('ui.series.per_row', series.data.rows)}</p>{:else}{@render whole('iterations')}{/if}</dd>

      <dt>{t('ui.series.data')}</dt>
      <dd>
        <span class="line">
          {#if series.data}<span class="file"><Icon name="file" /><span class="cut" title={series.data.name}>{series.data.name}</span><span class="unit">{plural('ui.count.rows', series.data.rows)}</span><Button variant="icon" icon="close" label={t('ui.series.data_forget', { name: series.data.name })} onclick={forget} /></span>{/if}
          <Button bind:element={picker} onclick={() => pickData(ws, doc)}>{t('ui.series.data_pick')}</Button>
        </span>
        {#if series.dataFailure}<p class="note bad"><Icon name="alert" small /><span>{failureText(series.dataFailure)}</span></p>{/if}
        {#if series.data}
          {const { name, columns, sample } = $derived(series.data)}
          <!-- svelte-ignore a11y_no_noninteractive_tabindex (défile au clavier) -->
          <div class="sample" tabindex="0" role="region" aria-label={t('ui.series.data_sample', { name })}>
            <table>
              <thead><tr>{#each columns as column, i (i)}<th title={column}>{column}</th>{/each}</tr></thead>
              <tbody>{#each sample as row, i (i)}<tr>{#each row as cell, j (j)}<td title={cell}>{cell}</td>{/each}</tr>{/each}</tbody>
            </table>
          </div>
        {:else}<p class="note">{t('ui.series.data_text')}</p>{/if}
      </dd>

      {#if series.tags.length}
        {@render tags('tags', 'ui.series.with_tags')}
        {@render tags('without', 'ui.series.without_tags')}
      {:else}
        <dt>{t('ui.series.tags')}</dt>
        <dd><p class="told">{t('ui.series.no_tags')}</p></dd>
      {/if}
      <dt>{t('ui.series.tested')}</dt>
      <dd><label class="choice"><input type="checkbox" bind:checked={series.filter.testedOnly} />{t('ui.series.tests_only')}</label></dd>

      <dt>{t('ui.series.scripts')}</dt>
      <dd class="scripts"><ScriptPermission {doc} /></dd>

      <dt>{t('ui.series.on_failure')}</dt>
      <dd>
        <label class="choice"><input type="checkbox" bind:checked={series.bail} />{t('ui.series.bail')}</label>
        <label class="choice"><input type="checkbox" bind:checked={series.failOnStatus} />{t('ui.series.fail_on_status')}</label>
      </dd>

      <dt><label for="series-delay">{t('ui.series.delay')}</label></dt>
      <dd>{@render whole('delay', 'ms')}</dd>
      <dt><label for="series-lanes">{t('ui.series.lanes')}</label></dt>
      <dd>{@render whole('lanes')}<p class="note">{t('ui.series.lanes_text')}</p></dd>
    </dl>
  </div>
</section>

<style>
  section { flex: 0 1 auto; min-height: 34px; max-height: 60%; display: flex; flex-direction: column; border-top: 1px solid var(--rule) }
  .open { min-height: 160px }
  .scroll[hidden] { display: none }
  .fold { display: flex; align-items: center; gap: 6px; flex: none; height: 34px; padding: 0 14px 0 10px; text-align: left }
  .fold:hover { background: var(--bg3) }
  .chevron { color: var(--text3); transition: transform var(--quick) }
  .chevron.down { transform: rotate(90deg) }
  .title { font-weight: 600 }
  .recap { min-width: 0; overflow: hidden; text-overflow: ellipsis; margin-left: var(--s3); color: var(--text2) }
  dl { padding: var(--s3) 14px var(--s5) }
  .told { padding-top: 5px; color: var(--text2) }
  .line { display: flex; flex-wrap: wrap; align-items: center; gap: 4px var(--s3) }
  .line :global([aria-pressed='true']) { background: var(--bg4); box-shadow: inset 0 -2px 0 var(--env-line) }
  .file { display: flex; align-items: center; gap: 6px; min-width: 0; max-width: 100% }
  .cut { min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap }
  .unit { white-space: nowrap }
  .scripts > :global(div) { padding: 2px 0 0 }
  .choice { display: flex; align-items: center; gap: var(--s3); min-height: 26px; cursor: pointer }
  .sample { max-width: 100%; margin-top: 6px; overflow-x: auto; border: 1px solid var(--rule); border-radius: var(--r1) }
  .sample table { width: auto; min-width: 100% }
  .sample :is(th, td) { max-width: 180px; height: 24px; padding: 0 8px; overflow: hidden; text-overflow: ellipsis; white-space: nowrap }
  .sample tr:last-child td { border-bottom: 0 }
</style>
