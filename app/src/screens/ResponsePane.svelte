<script lang="ts">
  import { type Snippet, untrack } from 'svelte'
  import Banner from '../components/Banner.svelte'
  import Button from '../components/Button.svelte'
  import Icon from '../components/Icon.svelte'
  import Keys from '../components/Keys.svelte'
  import PaneTabs from '../components/PaneTabs.svelte'
  import type { Environment, Exchange } from '../lib/api'
  import { environmentLook, paint } from '../lib/color'
  import { headline, hostOf, isUnsent, laps, phaseName, remarks } from '../lib/exchange'
  import { clock, duration, number, size, t } from '../lib/i18n.svelte'
  import { keysOf } from '../lib/shortcuts'
  import { clearResponse, send } from '../lib/state/actions'
  import { useWorkspace } from '../lib/state/context'
  import type { OpenDocument } from '../lib/state/documents.svelte'
  import { methodOf, type ResponseTab } from '../lib/state/workspace.svelte'
  import FailurePanel from './FailurePanel.svelte'
  import HeadersTable from './HeadersTable.svelte'
  import MissingPanel from './MissingPanel.svelte'
  import ResponseBody from './ResponseBody.svelte'
  import ScriptResults from './ScriptResults.svelte'
  import SendProgress from './SendProgress.svelte'
  import Timeline from './Timeline.svelte'

  /** `exchange` : réponse à montrer à la place de la dernière de ce document, celle d'une requête d'une série. `head` : au-dessus. */
  type Props = { doc: OpenDocument; isFinding: boolean; exchange?: Exchange | null; head?: Snippet }
  let { doc, isFinding = $bindable(), exchange = null, head }: Props = $props()
  const ws = useWorkspace()
  const sends = $derived(ws.sends.of(doc.id))
  const { broken, current } = $derived(sends)
  const shown = $derived(exchange ?? sends.shown)
  const isMissing = $derived(broken?.failure.code === 'request.missing_variables')

  // Une réponse rapide ne doit rien faire clignoter : le panneau d'attente tarde, davantage s'il cache une réponse.
  let elapsed = $state(0)
  $effect(() => {
    if (!current) return
    const { startedAt } = current
    const tick = () => (elapsed = Date.now() - startedAt)
    tick()
    const timer = setInterval(tick, 100)
    return () => clearInterval(timer)
  })
  const isWaiting = $derived(current !== null && elapsed >= (shown || broken ? 1000 : 300))
  // Le départ se dit une fois, quand l'attente s'affiche ; le chronomètre, jamais.
  $effect(() => {
    if (!isWaiting) return
    // Le navigateur attend l'utilisateur : c'est déjà dit, et « en cours » le contredirait.
    if (untrack(() => current?.steps.at(-1)?.phase === 'authorize')) return
    const host = untrack(() => hostOf(current?.address ?? ''))
    untrack(() => ws.dialogs.announce(host ? t('ui.send.started', { host }) : t('ui.progress.preparing')))
  })

  const checks = $derived(shown?.checks ?? [])
  const journal = $derived(shown?.journal ?? [])
  const hasResults = $derived(checks.length > 0 || journal.length > 0 || shown?.page === true)
  const passed = $derived(checks.filter(check => check.failure === null).length)
  const tab = $derived(ws.responseTab === 'checks' && !hasResults ? 'body' : ws.responseTab)
  const items = $derived<Array<{ id: ResponseTab; label: string; short?: string; count?: number | string; isBad?: boolean }>>([
    { id: 'body', label: t('ui.response.body') },
    { id: 'headers', label: t('ui.response.headers'), count: shown?.headers.length ?? 0 },
    { id: 'timeline', label: t('ui.response.timeline'), short: t('ui.response.timeline_short') },
    ...(hasResults ? [{ id: 'checks' as const, label: t('ui.scripts.results'), count: checks.length ? passed + '/' + checks.length : undefined, isBad: passed < checks.length }] : []),
  ])
  const nameOf = (environment: Environment | null) => environment?.name ?? t('ui.environment.none')
  const isElsewhere = (environment: Environment | null) => (environment?.path ?? null) !== (ws.environment?.path ?? null)
  /** Après une annulation : ce que le serveur a pu recevoir. Vide : une lecture, sans conséquence. */
  const aftermath = $derived.by(() => {
    if (!sends.mayHaveLeft) return t('ui.send.nothing_left')
    return ['GET', 'HEAD', 'OPTIONS'].includes(methodOf(doc)) ? '' : t('ui.send.maybe_received')
  })

  function showTimings(event: Event) {
    if (shown) ws.popups.show({ kind: 'timings', exchange: shown, anchor: (event.currentTarget as HTMLElement).getBoundingClientRect(), key: shown.response })
  }
  const hideTip = () => ws.popups.show(null)
  let pane: HTMLElement
  function clear() {
    clearResponse(ws, doc.id)
    // Le bouton part avec la réponse.
    pane.focus()
  }
</script>

{#snippet origin(environment: Environment | null, verb: string, title: string)}
  {#if isElsewhere(environment)}
    {const look = $derived(environmentLook(environment, ws.scheme))}
    <span class="origin" {title} {@attach paint(look)}>
      <Icon name={look.icon} /><span class="place"><span class="from">{verb}</span>{' '}{nameOf(environment)}</span>
    </span>
  {/if}
{/snippet}

<section class="pane" aria-label={t('ui.response.label')} aria-busy={current !== null} data-zone="response" tabindex="-1" bind:this={pane}>
  {@render head?.()}
  <div class="status">
    {#if current}
      <span class="code"><Icon name="clock" />{t('ui.response.pending')}</span>
      {@render origin(current.environment, t('ui.response.sent_to'), t('ui.response.sent_title', { to: nameOf(current.environment), now: ws.environmentName }))}
      <span class="push measure">{elapsed < 300 ? '' : t('ui.unit.seconds', { value: number(elapsed / 1000, 1) })}</span>
    {:else if shown}
      {const isGood = $derived(shown.status < 400)}
      <span class="code {isGood ? 'good' : 'bad'}" title="{shown.status} {shown.reason}"><Icon name={isGood ? 'check' : 'alert'} />{shown.status} <span class="reason">{shown.reason}</span></span>
      {#if shown.tls?.ignored}<span class="warn" title={t('ui.response.unverified')}><Icon name="lock" /><span class="sr">{t('ui.response.unverified')}</span></span>{/if}
      {@render origin(shown.environment, t('ui.response.from'), t('ui.response.from_title', { from: nameOf(shown.environment), now: ws.environmentName }))}
      <span class="push"></span>
      <button
        type="button"
        class="rail"
        aria-label={t('ui.response.rail', { phases: laps(shown.timings).map((lap) => `${phaseName(lap.phase)} ${duration(lap.ms)}`).join(', ') })}
        onclick={() => {
          hideTip()
          ws.responseTab = 'timeline'
        }}
        onpointerenter={showTimings}
        onpointerleave={hideTip}
        onfocus={(event) => event.currentTarget.matches(':focus-visible') && showTimings(event)}
        onblur={hideTip}
      >
        {#each laps(shown.timings).filter((lap) => lap.ms > 0) as lap (lap.phase)}<i class={{ wait: lap.phase === 'wait' }} style:flex-grow={lap.ms}></i>{/each}
      </button>
      <span class="measure">{duration(shown.timings.total)}</span>
      <span class="measure">{size(shown.size)}</span>
    {:else if broken}
      <span class={['code', { bad: broken.failure.code !== 'ui.cancelled' }]}>
        <Icon name={broken.failure.code === 'ui.cancelled' ? 'close' : 'alert'} />
        {broken.failure.code === 'ui.cancelled' ? t('ui.send.cancelled') : headline(broken.failure, broken.at)?.status ?? (isMissing || isUnsent(broken.steps) ? t('ui.send.not_sent') : t('ui.send.failed'))}
      </span>
    {:else}
      <span class="none">{t('ui.response.none')}</span>
    {/if}
    <!-- Le détail d'une série s'efface avec elle. -->
    {#if !current && !exchange && (shown || broken)}<span class={{ push: !shown }}><Button variant="icon" icon="close" label={t('ui.response.clear')} onclick={clear} /></span>{/if}
  </div>

  {#if current && isWaiting}
    <SendProgress {current} {elapsed} />
  {:else if shown}
    {#if sends.viewed}
      <Banner icon="clock">
        {t('ui.response.past', { time: clock(shown.sentAt), environment: nameOf(shown.environment) })}
        {#snippet actions()}<Button variant="quiet" onclick={() => ws.sends.back(doc.id)}>{t('ui.response.back')}</Button>{/snippet}
      </Banner>
    {:else if sends.isCancelled}
      <Banner icon="none">{t('ui.response.cancelled_keeps', { time: clock(shown.sentAt) })} {aftermath}</Banner>
    {/if}
    {#each remarks(shown) as remark (remark)}<Banner icon="alert">{remark}</Banner>{/each}
    {#key shown.response}
      <ResponseBody {doc} exchange={shown} isActive={tab === 'body'} bind:isFinding>
        {#snippet tabs()}<PaneTabs label={t('ui.response.label')} prefix="response" {items} value={tab} onchange={(id) => (ws.responseTab = id)} />{/snippet}
      </ResponseBody>
      {#if tab === 'headers'}
        <HeadersTable {doc} exchange={shown} />
      {:else if tab === 'timeline'}
        <Timeline {doc} exchange={shown} />
      {:else if tab === 'checks'}
        <ScriptResults exchange={shown} />
      {/if}
    {/key}
  {:else if broken}
    {#if broken.failure.code === 'ui.cancelled'}
      <div class="empty scroll">
        {#if aftermath}<p>{aftermath}</p>{/if}
        <Button shortcut="send" onclick={() => send(ws)}>{t('ui.action.retry')}</Button>
      </div>
    {:else if isMissing}{#each [doc] as own (own.id)}<MissingPanel doc={own} />{/each}{:else}<FailurePanel {doc} {broken} />{/if}
  {:else}
    <div class="empty">
      <p>{t('ui.response.will_show')}</p>
      <p><Keys keys={keysOf('send')} /> {t('ui.response.to_send')}</p>
    </div>
  {/if}
</section>

<style>
  .status { display: flex; align-items: center; flex: none; height: var(--bar); gap: var(--s4); padding: 0 var(--s4) 0 14px; white-space: nowrap; background: var(--bg3); border-bottom: 1px solid var(--rule) }
  .none { color: var(--text2) }
  .code { display: flex; align-items: center; gap: 6px; min-width: 0; font: 600 var(--t4)/1 var(--mono) }
  .code :global(svg) { stroke-width: 1.8 }
  .reason { overflow: hidden; text-overflow: ellipsis; padding: 3px 0 }
  .origin { display: flex; align-items: center; min-width: 0; max-width: 240px; gap: 5px; height: 22px; padding: 0 8px 0 6px; border: 1px solid var(--env-line); border-radius: var(--r1); background: var(--env-tint); color: var(--env-text); font-size: var(--t2) }
  .place { overflow: hidden; text-overflow: ellipsis }
  .rail { flex: 1; min-width: 48px; max-width: 124px; height: 24px; display: flex; align-items: center; gap: 1px; border-radius: var(--r1) }
  .rail i { display: block; flex: 0 1 0; height: 8px; min-width: 2px; background: var(--network) }
  .rail i:first-child { border-radius: 2px 0 0 2px }
  .rail i:last-child { border-radius: 0 2px 2px 0 }
  .rail i.wait { background: var(--waiting); height: 12px }
  .rail:hover i { height: 12px }
  .rail:hover i.wait { height: 16px }
  .measure { font: var(--t3)/1 var(--mono); color: var(--text) }
  @container (max-width: 520px) {
    .status:has(.origin) .rail { display: none }
    .from { position: absolute; width: 1px; height: 1px; overflow: hidden; clip-path: inset(50%) }
  }
  @container (max-width: 420px) { .rail, .status:has(.origin) .reason { display: none } }
</style>
