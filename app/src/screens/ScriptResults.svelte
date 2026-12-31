<script lang="ts">
  import Icon from '../components/Icon.svelte'
  import type { Check, ConsoleLine } from '../lib/api'
  import { t } from '../lib/i18n.svelte'

  let { checks, journal }: { checks: Array<Check>; journal: Array<ConsoleLine> } = $props()
</script>

<div class="scroll" id="response-panel" role="tabpanel" aria-labelledby="response-checks" tabindex="0">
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
