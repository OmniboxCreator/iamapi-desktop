<script lang="ts">
  import { plural, t } from '../lib/i18n.svelte'
  import { placeNear } from '../lib/place'
  import { secretsHeldBack, targetName } from '../lib/state/actions'
  import { type Completion, LIST_ID, optionId } from '../lib/state/completer.svelte'
  import { useWorkspace } from '../lib/state/context'
  import Icon from './Icon.svelte'

  let { completion }: { completion: Completion } = $props()
  const ws = useWorkspace()
  let list: HTMLElement
  let layer: HTMLElement
  /** Une valeur courte se lit d'un coup d'œil ; le reste est dans la bulle. */
  const SHORT = 60
  /** Coffre fermé : aucun secret n'a sa valeur, et rien ne dit qu'il lui en manque une. */
  const heldBack = $derived(ws.doc && secretsHeldBack(ws, ws.doc))

  $effect(() => {
    void completion.options
    placeNear(layer, completion.anchor, 4)
  })
  $effect(() => {
    list.querySelector(`#${optionId(Math.max(0, completion.active))}`)?.scrollIntoView({ block: 'nearest' })
  })
</script>

<!-- `pointerdown` ne donne pas le focus : le champ garderait sinon ce qui y est tapé, ou l'enverrait au coffre. -->
<div bind:this={layer} class="layer" role="presentation" onpointerdown={(event) => event.preventDefault()}>
  <div bind:this={list} id={LIST_ID} role="listbox" aria-label={t('ui.complete.label')} aria-describedby={completion.hidden ? `${LIST_ID}-more` : undefined} tabindex="-1">
    {#each completion.options as { text, variable }, i (text)}
      <!-- svelte-ignore a11y_click_events_have_key_events (clavier géré par le champ) -->
      <div class="option" role="option" id={optionId(i)} tabindex="-1" aria-selected={i === completion.active} onclick={() => ws.completer.accept(i)}>
        <span class="name mono">{variable?.name ?? text}</span>
        {#if variable}
          <span class={['value', { mono: !variable.secret && !variable.missing, bad: variable.missing && !(variable.secret && heldBack) }]}>
            {#if variable.missing && variable.secret && heldBack}{heldBack}{:else if variable.missing}{t('ui.variables.missing')}{:else if variable.secret}<Icon name="lock" small />{t('ui.complete.secret')}{:else}{(variable.value ?? '').slice(0, SHORT)}{/if}
          </span>
          <span class="origin">{targetName(ws, variable.origin.path)}</span>
        {/if}
      </div>
    {/each}
  </div>
  {#if completion.hidden}<p id="{LIST_ID}-more">{plural('ui.complete.more', completion.hidden)}</p>{/if}
</div>

<style>
  .layer { position: fixed; z-index: 25; display: flex; flex-direction: column; min-width: 200px; max-width: min(560px, calc(100% - 12px)); max-height: min(264px, calc(100% - 12px)); background: var(--bg3); border: 1px solid var(--edge-strong); border-radius: var(--r2); box-shadow: var(--shadow) }
  /* Mêmes colonnes d'une ligne à l'autre : nom, valeur, origine. */
  [role=listbox] { display: grid; grid-template-columns: auto minmax(60px, 1fr) auto; gap: 0 var(--s4); min-height: 0; padding: 4px; overflow: hidden auto }
  .option { display: grid; grid-template-columns: subgrid; grid-column: 1 / -1; align-items: center; height: 26px; padding: 0 8px; border-radius: var(--r1); white-space: nowrap; cursor: pointer }
  .option:hover { background: var(--bg4) }
  .option[aria-selected='true'] { background: var(--bg4); box-shadow: inset 3px 0 0 var(--env-line) }
  .name { max-width: 240px; overflow: hidden; text-overflow: ellipsis }
  .name:only-child { grid-column: 1 / -1; max-width: none }
  .value { display: flex; align-items: center; gap: 4px; min-width: 0; color: var(--text2); font-size: var(--t2); overflow: hidden; text-overflow: ellipsis }
  .bad { color: var(--bad) }
  .origin { max-width: 180px; color: var(--text3); font-size: var(--t2); overflow: hidden; text-overflow: ellipsis }
  p { flex: none; padding: 5px 12px 6px; border-top: 1px solid var(--rule); color: var(--text2); font-size: var(--t2) }
</style>
