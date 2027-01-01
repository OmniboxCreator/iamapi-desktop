<script lang="ts">
  import Banner from '../components/Banner.svelte'
  import Button from '../components/Button.svelte'
  import Icon from '../components/Icon.svelte'
  import type { Exchange } from '../lib/api'
  import { t } from '../lib/i18n.svelte'
  import { useWorkspace } from '../lib/state/context'

  /** `isAlone` : hors des onglets d'une réponse. */
  type Props = { exchange: Pick<Exchange, 'checks' | 'journal' | 'page' | 'response'>; isAlone?: boolean }
  let { exchange, isAlone = false }: Props = $props()
  const ws = useWorkspace()
  const { checks, journal } = $derived(exchange)
  const open = () => ws.attempt(ws.api.responseOpenPage({ response: exchange.response }))
</script>

<!-- svelte-ignore a11y_no_noninteractive_tabindex (défile au clavier) -->
<div class="scroll" id={isAlone ? undefined : 'response-panel'} role={isAlone ? 'region' : 'tabpanel'} aria-label={isAlone ? t('ui.scripts.results') : undefined} aria-labelledby={isAlone ? undefined : 'response-checks'} tabindex="0">
  {#if exchange.page}
    <Banner icon="none">
      {t('ui.scripts.page')}
      {#snippet actions()}<Button variant="quiet" onclick={open}>{t('ui.scripts.open_page')}</Button>{/snippet}
    </Banner>
  {/if}
  {#if checks.length}
    <ul aria-label={t('ui.scripts.results')}>
      {#each checks as { name, failure }, i (i)}
        {const isGood = $derived(failure === null)}
        <li class={{ failed: !isGood }}>
          <span class={isGood ? 'good' : 'bad'}><Icon name={isGood ? 'check' : 'close'} /></span>
          <span>{name}</span>
          <strong class={isGood ? 'good' : 'bad'}>{t(isGood ? 'ui.scripts.pass' : 'ui.scripts.fail')}</strong>
          {#if failure}<pre class="mono">{failure}</pre>{/if}
        </li>
      {/each}
    </ul>
  {/if}
  {#if journal.length}
    <h2 id="script-journal">{t('ui.scripts.journal')}</h2>
    <ul class="journal" aria-labelledby="script-journal">
      {#each journal as { level, text }, i (i)}
        <li class={level}>{#if level === 'warn' || level === 'error'}<Icon name="alert" />{/if}<pre class="mono">{text}</pre></li>
      {/each}
    </ul>
  {/if}
</div>

<style>
  ul { margin: 0; padding: 0; list-style: none }
  li { display: grid; grid-template-columns: 24px 1fr auto; align-items: center; padding: 9px 14px; border-bottom: 1px solid var(--rule); overflow-wrap: anywhere }
  li strong { padding-left: var(--s3); font-size: var(--t2) }
  li.failed { background: var(--bad-tint) }
  li.failed pre { grid-column: 2 / 4; margin-top: 6px }
  pre { min-width: 0; margin: 0; font-size: var(--t2); white-space: pre-wrap; overflow-wrap: anywhere }
  h2 { margin: 0; padding: var(--s4) 14px var(--s2); color: var(--text2); font-size: var(--t3) }
  .journal li { display: flex; gap: var(--s2); padding: 4px 14px }
  .journal .warn { color: var(--warn) }
  .journal .error { color: var(--bad) }
</style>
