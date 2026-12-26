<script lang="ts">
  import Icon from '../components/Icon.svelte'
  import BrowserWait from '../components/BrowserWait.svelte'
  import { hostOf, phaseName } from '../lib/exchange'
  import { duration, number, t } from '../lib/i18n.svelte'
  import { useWorkspace } from '../lib/state/context'
  import type { Current } from '../lib/state/sends.svelte'

  let { current, elapsed }: { current: Current; elapsed: number } = $props()
  const ws = useWorkspace()
  /** Celui qui reçoit l'envoi, pas celui de l'écran. */
  const host = $derived(hostOf(current.address))
  /** Rien n'attend le serveur : c'est à l'utilisateur de répondre, dans son navigateur. */
  const isBrowsing = $derived(current.steps.at(-1)?.phase === 'authorize')
  const limit = $derived(ws.settings.timeoutMs)
</script>

<div class="scroll">
  <h2>{isBrowsing ? t('ui.token.browser') : host ? t('ui.progress.waiting', { host }) : t('ui.progress.preparing')}</h2>
  <ol>
    {#each current.steps as step, i (i)}
      {const next = $derived(current.steps[i + 1])}
      <li class={{ now: !next }}>
        <Icon name={next ? 'check' : 'clock'} /><span>{phaseName(step.phase)}</span>
        <span class="mono">{next ? duration(next.at - step.at) : t('ui.unit.seconds', { value: number(elapsed / 1000, 1) })}</span>
      </li>
    {/each}
  </ol>
  {#if isBrowsing}
    <BrowserWait send={current.id} />
  {:else if limit}<p>{t('ui.progress.limit', { seconds: number(limit / 1000) })}</p>{/if}
</div>

<style>
  .scroll { display: grid; align-content: start; gap: var(--s5); padding: var(--s5) 18px var(--s6) }
  h2 { font-size: var(--t5); line-height: 1.25; text-wrap: balance; overflow-wrap: anywhere }
  p { color: var(--text2) }
  ol { display: grid; gap: 2px; max-width: 320px }
  li { display: grid; grid-template-columns: 24px 1fr auto; height: 26px; align-items: center }
  li :global(svg) { color: var(--good) }
  .now { font-weight: 600 }
  .now :global(svg) { color: var(--waiting) }
  .mono { font-weight: 400 }
</style>
