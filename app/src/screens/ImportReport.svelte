<script lang="ts">
  import { tick, untrack } from 'svelte'
  import Button from '../components/Button.svelte'
  import Choices from '../components/Choices.svelte'
  import Dialog from '../components/Dialog.svelte'
  import Icon from '../components/Icon.svelte'
  import Keys from '../components/Keys.svelte'
  import NameField from '../components/NameField.svelte'
  import Segments from '../components/Segments.svelte'
  import { failureText, number, plural, t } from '../lib/i18n.svelte'
  import { countRequests, type Filter, linesOf } from '../lib/imports'
  import { rowKey } from '../lib/tree'
  import { scopeName } from '../lib/state/actions'
  import { useWorkspace } from '../lib/state/context'
  import { destinations, type Importing } from '../lib/state/importing.svelte'
  import { nameless } from '../lib/state/items'
  import ImportLines from './ImportLines.svelte'

  /** Le même rapport avant et après : ce qui sera créé, ce qui ne sera pas repris et pourquoi, puis ce qui a été fait. */
  let props: { importing: Importing } = $props()
  const importing = untrack(() => props.importing)
  const ws = useWorkspace()
  const { plan, result, kept } = $derived(importing)
  const isEnvironment = $derived(plan.kind === 'postmanEnvironment')
  const lines = $derived(result?.lines ?? plan.lines)
  const counts = $derived(countRequests(lines))
  let filter = $state<Filter>('all')
  const places = $derived(destinations(ws, isEnvironment))
  const chosen = $derived(importing.to.collection === null ? '' : rowKey(importing.to.collection, importing.to.parent))
  const collectionName = $derived(ws.collections.find(({ id }) => id === (result?.collection ?? importing.to.collection))?.name ?? importing.name)
  /** Quelques noms suffisent ; tous vont au même endroit. */
  const SECRETS_SHOWN = 50
  const id = $props.id()
  const title = $derived(kept ? t('ui.import.undone_partly') : result ? t('ui.import.done_title') : t(isEnvironment ? 'ui.import.title_environment' : 'ui.import.title_collection'))
  const tabs = $derived([
    { id: 'all' as Filter, label: t('ui.import.all') },
    { id: 'converted' as Filter, label: t('ui.import.is_converted') },
    { id: 'degraded' as Filter, label: t('ui.import.is_degraded') },
    { id: 'ignored' as Filter, label: t('ui.import.is_ignored') },
  ].filter((tab) => tab.id === 'all' || linesOf(lines, tab.id).length))
  /** Le cadre, puis la liste, puis les secrets : la première fois, tout monter d'un coup retiendrait la page plus de 50 ms. */
  let drawn = $state(0)
  $effect(() => {
    if (drawn === 2) return
    // Le temps d'une image : ce qui est déjà monté se montre, et une touche passe.
    const wave = setTimeout(() => drawn++, 16)
    return () => clearTimeout(wave)
  })
  const close = () => (ws.sheet = null)
  let refusal = $state('')
  async function submit() {
    if (result || importing.isBusy) return
    refusal = ''
    await tick()
    refusal = nameless(importing.name)
    if (!refusal) await importing.apply()
  }
</script>

<Dialog {title} icon="download" size="large" onclose={close} onsubmit={submit}>
  {#if kept}
    <p class="lead">{t('ui.import.kept_text')}</p>
    <ul class="kept mono">{#each kept as path (path)}<li>{path}</li>{/each}</ul>
  {:else}
    <div class="board">
      <div class="side">
        {#if result}
          <p class="done"><Icon name="check" /><span>{isEnvironment ? t('ui.import.done_environment', { name: collectionName }) : plural('ui.import.done', counts.converted + counts.degraded, { name: collectionName })}</span></p>
          <p class="note">{t('ui.import.undo_text')}</p>
        {:else}
          <NameField id="{id}-name" label={t('ui.item.name')} bind:value={importing.name} failure={refusal} readonly={importing.isBusy} onchange={() => importing.place()} />
          <div class="places"><Choices label={t('ui.import.destination')} items={places} value={chosen} disabled={importing.isBusy} onchange={(key) => importing.place(places.find((place) => place.id === key)!.to)} /></div>
          <p class="note">{t(importing.to.collection !== null ? 'ui.import.into_text' : isEnvironment ? 'ui.import.alone_text' : 'ui.import.new_text')}</p>
        {/if}
        {#if plan.secrets.length && drawn > 1}
          <section>
            <h3><Icon name="lock" />{plural('ui.count.secrets', plan.secrets.length)}</h3>
            <p class="note">{t(result ? 'ui.import.secrets_done' : 'ui.import.secrets_text')}</p>
            <ul class="secrets">
              {#each plan.secrets.slice(0, SECRETS_SHOWN) as secret, i (i)}<li><span class="mono">{secret.name}</span><span class="fact">{scopeName(secret.scope, importing.to.collection === null && !result ? importing.name : collectionName)}</span></li>{/each}
              {#if plan.secrets.length > SECRETS_SHOWN}<li class="fact">{t('ui.import.secrets_more', { count: number(plan.secrets.length - SECRETS_SHOWN) })}</li>{/if}
            </ul>
          </section>
        {/if}
      </div>
      <section class="pane" aria-label={t('ui.import.lines')}>
        {#if drawn}
          {#if !isEnvironment}
            <p class="counts">
              <b>{plural('ui.import.requests', plan.requests)}</b>
              {#if counts.converted}<span class="converted"><Icon name="check" small />{plural('ui.import.converted', counts.converted)}</span>{/if}
              {#if counts.degraded}<span class="degraded"><Icon name="alert" small />{plural('ui.import.degraded', counts.degraded)}</span>{/if}
              {#if counts.ignored}<span class="ignored"><Icon name="close" small />{plural('ui.import.ignored', counts.ignored)}</span>{/if}
              {#if counts.others}<span class="others">{plural('ui.import.others', counts.others)}</span>{/if}
            </p>
            {#if counts.all !== plan.requests}<p class="mismatch" role="alert"><Icon name="alert" /><span>{t('ui.import.mismatch', { announced: number(plan.requests), shown: number(counts.all) })}</span></p>{/if}
          {/if}
          {#if tabs.length > 2}<div class="filter"><span class="sr" id="{id}-show">{t('ui.import.show')}</span><Segments labelledby="{id}-show" items={tabs} value={filter} onchange={(next) => (filter = next)} /></div>{/if}
          {#key filter}<ImportLines {id} lines={linesOf(lines, filter)} isDone={result !== null} />{/key}
        {/if}
      </section>
    </div>
  {/if}
  {#if importing.failure}<p class="refusal" role="alert"><Icon name="alert" /><span>{failureText(importing.failure)}</span></p>{/if}
  {#snippet footer()}
    {#if kept}
      <Button data-first onclick={close}>{t('ui.action.close')}</Button>
    {:else if result}
      <span class="undo"><Button onclick={() => importing.undo()}>{t('ui.import.undo')}</Button></span>
      <Button variant="strong" data-first onclick={close}>{t('ui.action.close')}</Button>
    {:else}
      {#if importing.progress}<span class="written">{t('ui.import.written', { written: number(importing.progress.written), total: number(importing.progress.total) })}</span>{/if}
      <!-- Un seul bouton : remplacé pendant l'écriture, il perdrait le focus. -->
      <Button onclick={() => (importing.progress ? importing.stop() : close())}>
        {#if importing.progress}{t(importing.isStopping ? 'ui.import.stopping' : 'ui.import.undo')}{:else}{t('ui.action.cancel')}<Keys keys={['Escape']} />{/if}
      </Button>
      <Button type="submit" variant="strong">{t(importing.isBusy ? 'ui.import.doing' : 'ui.import.do')}<Keys keys={['Enter']} /></Button>
    {/if}
  {/snippet}
</Dialog>

<style>
  .lead { flex: none; margin-bottom: var(--s4); color: var(--text2) }
  .kept { flex: 1; min-height: 0; overflow: auto; padding: 8px 14px; background: var(--bg2); border: 1px solid var(--edge-strong); border-radius: var(--r2); line-height: 24px; overflow-wrap: anywhere }
  .board { flex: 1; min-height: 0; display: flex; gap: var(--s5) }
  .side { flex: 0 0 256px; min-width: 0; overflow: auto; padding: 2px }
  .places { margin-top: var(--s4) }
  .done { display: flex; gap: var(--s3); font-weight: 600; overflow-wrap: anywhere }
  .done :global(svg) { margin-top: 2px; color: var(--good) }
  section h3 { display: flex; align-items: center; gap: 6px; margin-top: var(--s5); padding-top: var(--s4); border-top: 1px solid var(--rule); font-size: var(--t3) }
  h3 :global(svg) { color: var(--text2) }
  .secrets { margin-top: var(--s3) }
  .secrets li { padding: 5px 0; overflow-wrap: anywhere; line-height: 1.4; unicode-bidi: isolate }
  .secrets li + li { border-top: 1px solid var(--rule) }
  .secrets .mono { display: block; font-size: var(--t2) }
  .fact { color: var(--text2); font-size: var(--t2) }
  .pane { flex: 1; border: 1px solid var(--edge-strong); border-radius: var(--r2) }
  .counts { flex: none; display: flex; flex-wrap: wrap; gap: 2px var(--s5); padding: 9px 14px; color: var(--text2) }
  .counts b { color: var(--text); font-weight: 600 }
  .counts span { display: inline-flex; align-items: center; gap: 5px }
  .converted :global(svg) { color: var(--good) }
  .degraded :global(svg) { color: var(--warn) }
  .ignored :global(svg) { color: var(--bad) }
  .mismatch, .refusal { flex: none; display: flex; gap: var(--s3); padding: 8px 14px; background: var(--bad-tint) }
  .mismatch :global(svg), .refusal :global(svg) { margin-top: 1px; color: var(--bad) }
  .refusal { margin-top: var(--s4); border-radius: var(--r2) }
  .filter { flex: none; padding: 0 14px 9px; border-bottom: 1px solid var(--rule) }
  .filter:first-child { padding-top: 9px }
  .counts:last-of-type:not(:has(+ .filter)) { border-bottom: 1px solid var(--rule) }
  .undo, .written { margin-right: auto }
  .written { align-self: center; color: var(--text2); font-variant-numeric: tabular-nums }
  @media (max-width: 860px) {
    .board { flex: none; flex-direction: column }
    .side { flex: none; overflow: visible }
    .pane { flex: none; height: 420px }
  }
</style>
