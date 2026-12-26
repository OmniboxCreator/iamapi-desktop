<script lang="ts">
  import type { Snippet } from 'svelte'
  import type { HTMLButtonAttributes } from 'svelte/elements'
  import type { IconName } from '../lib/icons'
  import { ariaOf, hint, keysOf, type Shortcut } from '../lib/shortcuts'
  import Icon from './Icon.svelte'
  import Keys from './Keys.svelte'

  type Props = HTMLButtonAttributes & {
    /** `icon` : une icône seule, nommée par `label`. */
    variant?: 'plain' | 'strong' | 'quiet' | 'icon'
    icon?: IconName
    label?: string
    shortcut?: Shortcut
    children?: Snippet
    element?: HTMLButtonElement
  }
  let { variant = 'plain', icon, label, shortcut, children, element = $bindable(), ...rest }: Props = $props()
  const title = $derived(label && (shortcut ? hint(label, shortcut) : label))
</script>

<button bind:this={element} type="button" class={variant} {title} aria-label={label} aria-keyshortcuts={shortcut && ariaOf(shortcut)} {...rest}>
  {#if icon}<Icon name={icon} />{/if}
  {@render children?.()}
  {#if shortcut && variant !== 'icon'}<Keys keys={keysOf(shortcut)} />{/if}
</button>

<style>
  button { display: inline-flex; align-items: center; justify-content: center; gap: 6px; flex: none; height: 26px; padding: 0 10px; border: 1px solid var(--edge-strong); border-radius: var(--r2); color: var(--text); transition: background var(--quick) }
  button:hover:enabled { background: var(--bg4) }
  .strong { background: var(--env); border-color: var(--env-line); color: var(--env-ink); font-weight: 600 }
  .strong:hover:enabled { background: var(--env); text-decoration: underline; text-underline-offset: 3px }
  .strong:focus-visible { outline-offset: 2px }
  .strong :global(kbd) { color: inherit; border-color: currentColor }
  .quiet { border-color: transparent; color: var(--text2); padding: 0 8px }
  .quiet:hover:enabled { color: var(--text) }
  .icon { width: 26px; padding: 0; border-color: transparent; border-radius: var(--r1); color: var(--text2) }
  .icon:hover:enabled { color: var(--text) }
  .icon[aria-pressed='true'], .icon[aria-expanded='true'] { background: var(--bg4); color: var(--text); border-color: var(--edge-strong) }
</style>
