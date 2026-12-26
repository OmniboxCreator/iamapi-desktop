<script lang="ts" generics="Id extends string">
  import type { IconName } from '../lib/icons'
  import Button from './Button.svelte'

  /** Un choix parmi quelques-uns, tous à l'écran. `isFirst` : reçoit le focus à l'ouverture du dialogue. */
  type Props = { labelledby: string; items: Array<{ id: Id; label: string; icon?: IconName }>; value: Id; onchange: (id: Id) => void; isFirst?: boolean }
  let { labelledby, items, value, onchange, isFirst = false }: Props = $props()
</script>

<span role="group" aria-labelledby={labelledby}>
  {#each items as { id, label, icon } (id)}<Button {icon} data-first={isFirst && id === value ? '' : undefined} aria-pressed={id === value} onclick={() => onchange(id)}>{label}</Button>{/each}
</span>

<style>
  span { display: inline-flex; flex-wrap: wrap; vertical-align: top; line-height: 1.4; border: 1px solid var(--edge-strong); border-radius: var(--r2) }
  span :global(button) { height: 28px; border-color: transparent; color: var(--text2) }
  /* Les deux teintes de fond sont trop proches : le trait, celui des onglets, dit seul lequel est choisi. */
  span :global([aria-pressed='true']) { background: var(--bg4); color: var(--text); border-radius: var(--r1); box-shadow: inset 0 -2px 0 var(--env-line) }
</style>
