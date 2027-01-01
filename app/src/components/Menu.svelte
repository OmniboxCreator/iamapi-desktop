<script lang="ts">
  import { untrack } from 'svelte'
  import { paint } from '../lib/color'
  import { placeNear } from '../lib/place'
  import { useWorkspace } from '../lib/state/context'
  import type { MenuItem, MenuRequest } from '../lib/state/popups.svelte'
  import Icon from './Icon.svelte'
  import Keys from './Keys.svelte'
  import Method from './Method.svelte'

  let { menu }: { menu: MenuRequest } = $props()
  const ws = useWorkspace()
  const { popups } = ws
  // Lus une fois : fermer le menu vide aussitôt la demande.
  const { anchor, back = anchor, pick } = untrack(() => menu)
  let element: HTMLElement

  const groups = $derived.by(() => {
    const out: Array<{ label: string; items: Array<MenuItem> }> = []
    for (const item of menu.items) {
      const label = item.group ?? ''
      if (out.at(-1)?.label === label) out.at(-1)!.items.push(item)
      else out.push({ label, items: [item] })
    }
    return out
  })

  const buttons = () => [...element.querySelectorAll('button')]

  function open(node: HTMLElement) {
    placeNear(node, anchor.getBoundingClientRect(), 4)
    const all = buttons()
    ;(all.find((button) => button.ariaChecked === 'true') ?? all[0])?.focus()
  }

  function close(isDone: boolean) {
    popups.menu = null
    if (isDone && back.isConnected) back.focus()
  }

  function choose(id: string) {
    close(true)
    void pick(id)
  }

  function onkeydown(event: KeyboardEvent) {
    const all = buttons()
    const at = all.indexOf(document.activeElement as HTMLButtonElement)
    const moves: Record<string, number> = { ArrowDown: (at + 1) % all.length, ArrowUp: (at - 1 + all.length) % all.length, Home: 0, End: all.length - 1 }
    const next = moves[event.key]
    if (next !== undefined) all[next]?.focus()
    else if (event.key === 'Escape' || event.key === 'Tab') close(true)
    else return
    event.preventDefault()
    event.stopPropagation()
  }
</script>

<svelte:window
  onpointerdowncapture={(event) => {
    // Le bouton qui a ouvert le menu le referme lui-même.
    if (!element.contains(event.target as Node) && !anchor.contains(event.target as Node)) close(false)
  }}
  onresize={() => close(false)}
/>

<div bind:this={element} {@attach open} role="menu" tabindex="-1" aria-label={menu.label} {onkeydown}>
  {#each groups as group, i (i)}
    {#if group.label}<div role="group" aria-label={group.label}><p aria-hidden="true">{group.label}</p>{@render choices(group.items)}</div>{:else}{@render choices(group.items)}{/if}
  {/each}
</div>

{#snippet choices(items: Array<MenuItem>)}
  {const hasIcons = $derived(items.some((item) => item.icon || item.look))}
  {#each items as item (item.id)}
    <button
      type="button"
      role={item.checked === undefined ? 'menuitem' : 'menuitemradio'}
      aria-checked={item.checked}
      tabindex="-1"
      title={item.label}
      class={{ bad: item.danger }}
      {@attach item.look && paint(item.look)}
      onclick={() => choose(item.id)}
    >
      {#if item.checked !== undefined}<span class="mark">{#if item.checked}<Icon name="check" />{/if}</span>{/if}
      {#if item.look}<span class="badge"><Icon name={item.look.icon} /></span>{:else if item.icon}<Icon name={item.icon} />{:else if hasIcons}<span class="mark"></span>{/if}
      {#if item.method !== undefined}<span class="method"><Method method={item.method} /></span>{/if}
      {#if item.label !== item.method}<span class="label">{item.label}</span>{/if}
      {#if item.hint}<span class="hint">{item.hint}</span>{/if}
      {#if item.guard}<span class={['guard', { push: !item.hint }]}><Icon name="production" small /><span class="sr">, {item.guard}</span></span>{/if}
      {#if item.keys}<span class="push"><Keys keys={item.keys} /></span>{/if}
    </button>
  {/each}
{/snippet}

<style>
  [role=menu] { position: fixed; z-index: 20; min-width: 200px; max-width: min(420px, calc(100% - 12px)); max-height: calc(100% - 56px); overflow: auto; padding: 4px; background: var(--bg3); border: 1px solid var(--edge-strong); border-radius: var(--r2); box-shadow: var(--shadow) }
  button { display: flex; align-items: center; gap: var(--s3); width: 100%; min-height: 28px; padding: 3px 8px; border-radius: var(--r1); text-align: left }
  button:hover, button:focus { background: var(--bg4) }
  .mark { width: 16px; flex: none }
  [role=group] + [role=group] { margin-top: 4px; padding-top: 4px; border-top: 1px solid var(--rule) }
  p { padding: 4px 8px 2px; color: var(--text3); font-size: var(--t2) }
  .method { min-width: 44px }
  .label { min-width: 0; overflow: hidden; text-overflow: ellipsis }
  .guard { color: var(--env-text) }
  .hint { margin-left: auto; padding-left: var(--s5); color: var(--text2); font: var(--t2)/1.3 var(--mono); min-width: 60px; overflow: hidden; text-overflow: ellipsis }
  .push { padding-left: var(--s5) }
  .badge { flex: none; display: grid; place-items: center; width: 22px; height: 22px; border-radius: var(--r1); background: var(--env); color: var(--env-ink) }
</style>
