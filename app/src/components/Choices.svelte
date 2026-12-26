<script lang="ts" generics="Id extends string | null">
  import type { IconName } from '../lib/icons'
  import Icon from './Icon.svelte'

  /** Liste où l'on choisit une place : dossier, niveau, collection. `level` : retrait, à partir de 1. */
  type Item = { id: Id; label: string; icon?: IconName; level?: number; hint?: string }
  type Props = { label: string; items: Array<Item>; value: Id; onchange: (id: Id) => void; disabled?: boolean }
  let { label, items, value, onchange, disabled = false }: Props = $props()
  const id = $props.id()
</script>

<fieldset {disabled}>
  <legend>{label}</legend>
  <div class="list">
    {#each items as item (item.id)}
      <label class={{ chosen: item.id === value }} style:padding-left="{((item.level ?? 1) - 1) * 16 + 12}px">
        <input type="radio" name={id} class="sr" checked={item.id === value} onchange={() => onchange(item.id)} />
        {#if item.icon}<Icon name={item.icon} />{/if}<span class="name">{item.label}</span>
        {#if item.hint}<span class="hint">{item.hint}</span>{/if}
      </label>
    {/each}
  </div>
</fieldset>

<style>
  fieldset { min-width: 0; margin: 0; padding: 0; border: 0 }
  legend { padding: 0; margin-bottom: 6px; color: var(--text2) }
  .list { max-height: 260px; overflow: auto; padding: 4px 0; background: var(--bg2); border: 1px solid var(--edge-strong); border-radius: var(--r2) }
  label { position: relative; display: flex; align-items: center; gap: var(--s3); min-height: var(--row); padding-right: 12px; cursor: pointer }
  label:hover { background: var(--bg3) }
  .chosen, .chosen:hover { background: var(--bg4); box-shadow: inset 3px 0 0 var(--env-line) }
  label:has(:focus-visible) { outline: 2px solid var(--focus); outline-offset: -2px }
  .name { min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap }
  .hint { flex: none; margin-left: auto; color: var(--text3); font: var(--t1)/1 var(--mono) }
  @media (forced-colors: active) { .chosen { outline: 2px solid Highlight; outline-offset: -2px } }
</style>
