<script lang="ts" generics="Id extends string">
  import { plural } from '../lib/i18n.svelte'
  import Icon from './Icon.svelte'

  /** `issues` : champs de ce volet que le cœur n'a pas su lire. */
  type Item = { id: Id; label: string; short?: string; count?: number | string; isBad?: boolean; issues?: number }
  type Props = {
    label: string
    /** Préfixe des identifiants : l'onglet `x` commande le panneau `<prefix>-panel`. */
    prefix: string
    items: Array<Item>
    value: Id
    onchange: (id: Id) => void
  }
  let { label, prefix, items, value, onchange }: Props = $props()
  let list: HTMLElement

  // Une autre requête montre un autre volet : le focus suit l'onglet choisi, il ne reste pas sur l'ancien.
  $effect(() => {
    void value
    if (list.contains(document.activeElement)) list.querySelector<HTMLElement>('[aria-selected=true]')?.focus()
  })

  function onkeydown(event: KeyboardEvent) {
    const at = items.findIndex((item) => item.id === value)
    const moves: Record<string, number> = { ArrowRight: (at + 1) % items.length, ArrowLeft: (at - 1 + items.length) % items.length, Home: 0, End: items.length - 1 }
    const next = moves[event.key]
    if (next === undefined) return
    event.preventDefault()
    onchange(items[next]!.id)
    list.querySelectorAll('button')[next]?.focus()
  }
</script>

<div bind:this={list} role="tablist" aria-label={label} tabindex="-1" {onkeydown}>
  {#each items as item (item.id)}
    <button type="button" role="tab" id="{prefix}-{item.id}" aria-selected={item.id === value} aria-controls="{prefix}-panel" tabindex={item.id === value ? 0 : -1} onclick={() => onchange(item.id)}>
      <span class="long">{item.label}</span><span class="short" aria-hidden="true">{item.short ?? item.label}</span>
      {#if item.count}<span class={['count', { bad: item.isBad }]}>{item.count}</span>{/if}
      {#if item.issues}<span class="issues bad"><Icon name="alert" small /><span aria-hidden="true">{item.issues}</span><span class="sr">, {plural('ui.count.issues', item.issues)}</span></span>{/if}
    </button>
  {/each}
</div>

<style>
  div { display: flex; align-self: stretch; min-width: 0; overflow-x: auto; scrollbar-width: none }
  button { position: relative; display: flex; align-items: center; gap: 6px; padding: 0 10px; color: var(--text2) }
  button:hover, button[aria-selected='true'] { color: var(--text) }
  button[aria-selected='true']::after { content: ''; position: absolute; inset: auto 10px -1px; height: 3px; background: var(--env-line) }
  .count { font: var(--t1)/1 var(--mono); color: var(--text3) }
  .count.bad { color: var(--bad) }
  .issues { display: flex; align-items: center; gap: 3px; font: var(--t1)/1 var(--mono) }
  .short { display: none }
  @container (max-width: 650px) {
    div:has(#request-scripts) {
      .long { position: absolute; width: 1px; height: 1px; overflow: hidden; clip-path: inset(50%) }
      .short { display: inline }
      button { padding: 0 5px }
      button[aria-selected='true']::after { inset-inline: 5px }
    }
  }
  @container (max-width: 470px) {
    /* Le nom complet reste celui que lit un lecteur d'écran. */
    .long { position: absolute; width: 1px; height: 1px; overflow: hidden; clip-path: inset(50%) }
    .short { display: inline }
    button { padding: 0 8px }
    button[aria-selected='true']::after { inset-inline: 8px }
  }
</style>
