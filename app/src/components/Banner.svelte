<script lang="ts">
  import type { Snippet } from 'svelte'
  import type { IconName } from '../lib/icons'
  import Icon from './Icon.svelte'

  type Props = { icon: IconName; tone?: 'plain' | 'bad'; children: Snippet; actions?: Snippet }
  /** Visuel seulement : une région insérée déjà remplie n'est pas toujours lue. L'annonce passe par `dialogs.announce`. */
  let { icon, tone = 'plain', children, actions }: Props = $props()
</script>

<div class={tone}>
  <Icon name={icon} />
  <span>{@render children()}</span>
  {#if actions}<span class="actions">{@render actions()}</span>{/if}
</div>

<style>
  div { display: flex; flex-wrap: wrap; align-items: center; gap: var(--s3); flex: none; min-height: 34px; padding: 4px var(--s3) 4px 14px; border-bottom: 1px solid var(--rule); background: var(--bg4); color: var(--text) }
  div > :global(svg) { color: var(--text2) }
  .bad { background: var(--bad-tint) }
  .bad > :global(svg) { color: var(--bad) }
  div > span:not(.actions) { flex: 1 1 200px; min-width: 0; overflow-wrap: anywhere }
  .actions { display: flex; flex-wrap: wrap; gap: var(--s2) }
  .actions :global(button) { height: 24px }
</style>
