<script lang="ts">
  import { laps, phaseName } from '../lib/exchange'
  import { duration, failureText, t } from '../lib/i18n.svelte'
  import { placeNear } from '../lib/place'
  import { secretsHeldBack, targetName } from '../lib/state/actions'
  import { useWorkspace } from '../lib/state/context'
  import { editVariable, nameHere } from '../lib/state/naming'
  import type { Tip } from '../lib/state/popups.svelte'
  import { keysOf } from '../lib/shortcuts'
  import { DOTS } from '../lib/template'
  import Button from './Button.svelte'
  import Keys from './Keys.svelte'

  let { tip }: { tip: Tip } = $props()
  const ws = useWorkspace()
  const context = $derived(ws.doc && ws.contexts.of(ws.doc.id))
  const variable = $derived(tip.kind === 'variable' ? (context?.variables?.get(tip.name) ?? null) : null)
  /** Pas encore lues, ou illisibles : rien ne permet de dire que celle-ci est sans valeur. */
  const unread = $derived(context?.variables ? '' : context?.unread ? t('ui.variables.unreadable', { reason: failureText(context.unread) }) : t('ui.variables.reading'))
  /** Déclaré secret, et hors de portée pour l'instant. */
  const heldBack = $derived(unread || (variable?.secret && variable.missing && ws.doc ? secretsHeldBack(ws, ws.doc) : null))
  const isFilled = $derived(Boolean(unread) || (variable !== null && !variable.missing))
</script>

<!-- `pointerdown` ne prend pas le focus : le champ garde sa sélection et son curseur. -->
<!-- `popover` : au-dessus d'un dialogue ouvert aussi. -->
<div class="tip" role="presentation" popover="manual" {@attach (node) => node.showPopover()} {@attach (node) => placeNear(node, tip.anchor, 6, tip.isAbove)} onpointerdown={(event) => event.preventDefault()}>
  {#if tip.kind !== 'selection'}
    <div id="tip" role="tooltip">
      {#if tip.kind === 'timings'}
        <dl class="timings">
          {#each laps(tip.exchange.timings) as lap (lap.phase)}<dt class={{ wait: lap.phase === 'wait' }}>{phaseName(lap.phase)}</dt><dd>{duration(lap.ms)}</dd>{/each}
          <dt class="total">{t('ui.timeline.total')}</dt><dd class="total">{duration(tip.exchange.timings.total)}</dd>
        </dl>
      {:else if tip.kind === 'text'}
        <div class="value">{tip.text}</div>
      {:else}
        <div class={['value mono', { bad: (!variable || variable.missing) && !heldBack }]}>
          {#if heldBack}{heldBack}{:else if !variable || variable.missing}{ws.doc?.kind === 'environment' ? t('ui.variables.missing') : t('ui.variables.missing_in', { environment: ws.environmentName })}{:else}{variable.secret ? DOTS : variable.value}{/if}
        </div>
        <dl>
          <dt>{t('ui.variables.variable')}</dt><dd class="mono">{tip.name}</dd>
          {#if variable}<dt>{t('ui.variables.origin')}</dt><dd>{variable.secret ? t('ui.secret.where_short', { place: targetName(ws, variable.origin.path) }) : targetName(ws, variable.origin.path)}</dd>{/if}
          {#if variable?.shadows.length}<dt>{t('ui.variables.replaces')}</dt><dd>{variable.shadows.map((origin) => targetName(ws, origin.path)).join(', ')}</dd>{/if}
        </dl>
      {/if}
    </div>
  {/if}
  {#if tip.kind === 'variable'}
    <div class="act"><Button variant="quiet" icon="edit" onclick={() => editVariable(ws, tip.name)}>{t(isFilled ? 'ui.variables.edit' : 'ui.variables.fill')}<Keys keys={keysOf('variable')} /></Button></div>
  {:else if tip.kind === 'selection'}
    <Button variant="quiet" onclick={() => nameHere(ws)}>{t('ui.extract.title')}<Keys keys={keysOf('variable')} /></Button>
  {/if}
</div>

<style>
  .tip { position: fixed; inset: auto; margin: 0; overflow: visible; color: inherit; z-index: 30; max-width: min(560px, calc(100% - 12px)); padding: 9px 12px; background: var(--bg3); border: 1px solid var(--edge-strong); border-radius: var(--r2); box-shadow: var(--shadow) }
  /* Le pointeur passe du mot à la bulle sans la quitter. */
  .tip::before { content: ''; position: absolute; inset: -8px 0; z-index: -1 }
  .tip:not(:has([role=tooltip])) { padding: 3px }
  .act { margin: 7px -8px -4px; padding-top: 5px; border-top: 1px solid var(--rule) }
  .tip :global(button) { color: var(--text) }
  .value { font-size: var(--t3); line-height: 1.4; overflow-wrap: anywhere }
  dl { display: grid; grid-template-columns: max-content 1fr; gap: 2px var(--s4); margin-top: 5px; font-size: var(--t2); color: var(--text2) }
  dt { color: var(--text3) }
  .timings { gap: 3px 0; margin: 0 }
  .timings dt { display: flex; align-items: center; gap: var(--s3); color: var(--text2) }
  .timings dt::before { content: ''; width: 8px; height: 8px; background: var(--network) }
  .timings .wait::before { height: 12px; margin: -2px 0; background: var(--waiting) }
  .timings dd { padding-left: var(--s6); text-align: right; font-family: var(--mono) }
  .timings .total { padding-top: 4px; border-top: 1px solid var(--rule); color: var(--text) }
  .timings .total::before { visibility: hidden }
</style>
