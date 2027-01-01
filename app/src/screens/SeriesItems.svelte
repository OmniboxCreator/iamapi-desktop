<script lang="ts">
  import Icon from '../components/Icon.svelte'
  import Method from '../components/Method.svelte'
  import type { RelPath, SeriesItem } from '../lib/api'
  import { failureText, number, t } from '../lib/i18n.svelte'
  import { EdgeScroll } from '../lib/scroll'
  import { useWorkspace } from '../lib/state/context'
  import type { DocumentSeries } from '../lib/state/series.svelte'

  /**
   * Requêtes à jouer, dans leur ordre : une case chacune, et les gestes de l'arbre pour les déplacer. Seules les visibles sont dessinées.
   * `folderOf` : dossiers qui mènent à une requête.
   */
  let { series, folderOf }: { series: DocumentSeries; folderOf: (path: RelPath) => string } = $props()
  const ws = useWorkspace()
  const ROW = 28
  const OVERSCAN = 8
  let scroller: HTMLElement
  let label: HTMLElement
  let scrollTop = $state(0)
  let height = $state(0)
  let current = $state<RelPath | null>(null)
  let cut = $state<RelPath | null>(null)
  let dragged = $state<RelPath | null>(null)
  let over = $state.raw<{ path: RelPath; side: 'before' | 'after' } | null>(null)
  const edge = new EdgeScroll()

  const items = $derived(series.shown)
  const active = $derived(Math.max(0, items.findIndex(({ path }) => path === current)))
  const rendered = $derived.by(() => {
    const first = Math.max(0, Math.floor(scrollTop / ROW) - OVERSCAN)
    const last = Math.min(items.length, Math.ceil((scrollTop + height) / ROW) + OVERSCAN)
    const part = items.slice(first, last).map((item, i) => ({ item, index: first + i }))
    // La ligne choisie et celle qui glisse restent dans la page : le lecteur d'écran et le geste les y cherchent.
    for (const index of new Set([active, items.findIndex(({ path }) => path === dragged)])) if (items[index] && (index < first || index >= last)) part.push({ item: items[index], index })
    return part
  })

  function choose(index: number) {
    const at = Math.min(items.length - 1, Math.max(0, index))
    current = items[at]?.path ?? null
    const top = at * ROW
    if (top < scroller.scrollTop) scroller.scrollTop = top
    else if (top + ROW > scroller.scrollTop + height) scroller.scrollTop = top + ROW - height
  }
  function toggle({ path }: SeriesItem) {
    current = path
    if (!series.off.delete(path)) series.off.add(path)
  }

  /** Elle garde le focus à sa nouvelle place, et dit où elle est. */
  function move(path: RelPath, target: RelPath | undefined, side: 'before' | 'after') {
    if (!target || path === target) return
    series.move(path, target, side)
    const at = series.shown.findIndex((item) => item.path === path)
    choose(at)
    ws.dialogs.announce(t('ui.table.moved', { position: number(at + 1), total: number(series.shown.length) }))
  }
  const step = (by: -1 | 1) => items[active] && move(items[active].path, items[active + by]?.path, by < 0 ? 'before' : 'after')
  function take({ path, name }: SeriesItem) {
    cut = path
    ws.say('ui.series.cut', { name })
  }
  function paste(target: SeriesItem) {
    const path = cut!
    cut = null
    move(path, target.path, 'after')
  }
  function renounce() {
    cut = null
    ws.say('ui.item.uncut')
  }

  function openMenu(item: SeriesItem) {
    current = item.path
    const at = active
    const actions: Record<string, () => unknown> = { up: () => step(-1), down: () => step(1), cut: () => take(item), paste: () => paste(item) }
    ws.popups.open({
      anchor: document.getElementById(`series-item-${at}`)!,
      back: scroller,
      label: t('ui.item.menu', { name: item.name }),
      items: [
        ...(at > 0 ? [{ id: 'up', label: t('ui.table.up'), keys: ['Alt', '↑'] }] : []),
        ...(at < items.length - 1 ? [{ id: 'down', label: t('ui.table.down'), keys: ['Alt', '↓'] }] : []),
        { id: 'cut', label: t('ui.item.cut_do'), keys: ['Control', 'X'] },
        ...(cut && cut !== item.path ? [{ id: 'paste', label: t('ui.item.paste'), keys: ['Control', 'V'] }] : []),
      ],
      pick: (id) => actions[id]!(),
    })
  }

  function actionOf(event: KeyboardEvent, item: SeriesItem): (() => unknown) | undefined {
    if (event.key === 'ContextMenu' || (event.shiftKey && event.key === 'F10')) return () => openMenu(item)
    if (event.altKey) return { ArrowUp: () => step(-1), ArrowDown: () => step(1) }[event.key]
    if (event.ctrlKey) return { x: () => take(item), v: () => cut && paste(item) }[event.key.toLowerCase()]
    const page = Math.max(1, Math.floor(height / ROW) - 1)
    return {
      ArrowDown: () => choose(active + 1),
      ArrowUp: () => choose(active - 1),
      PageDown: () => choose(active + page),
      PageUp: () => choose(active - page),
      Home: () => choose(0),
      End: () => choose(items.length - 1),
      ' ': () => toggle(item),
      ...(cut && { Escape: renounce }),
    }[event.key]
  }
  function onkeydown(event: KeyboardEvent) {
    const item = items[active]
    const action = item && actionOf(event, item)
    if (!action) return
    event.preventDefault()
    event.stopPropagation()
    action()
  }

  function ondragstart(event: DragEvent, { path, name }: SeriesItem) {
    dragged = path
    event.dataTransfer!.effectAllowed = 'move'
    // WebKit ne commence pas un glisser sans donnée, et dessine la ligne entière, opaque : une étiquette laisse voir le trait.
    event.dataTransfer!.setData('text/plain', name)
    label.textContent = name
    event.dataTransfer!.setDragImage(label, -16, -12)
  }
  function ondragover(event: DragEvent) {
    if (!dragged) return
    event.preventDefault()
    edge.follow(event.clientY, scroller)
    const y = event.clientY - scroller.getBoundingClientRect().top + scroller.scrollTop
    const at = Math.min(items.length - 1, Math.floor(y / ROW))
    const side = y / ROW - at < 0.5 ? 'before' : 'after'
    const { path } = items[at]!
    if (over?.path !== path || over.side !== side) over = { path, side }
  }
  function stop() {
    edge.stop()
    dragged = over = null
  }
  function ondrop(event: DragEvent) {
    event.preventDefault()
    const [path, place] = [dragged, over]
    stop()
    if (path && place) move(path, place.path, place.side)
  }
  function ondragleave({ clientX, clientY }: DragEvent) {
    const { left, right, top, bottom } = scroller.getBoundingClientRect()
    if (clientX >= left && clientX < right && clientY >= top && clientY < bottom) return
    edge.stop()
    over = null
  }
</script>

<div
  class="scroller"
  role="listbox"
  aria-label={t('ui.series.items')}
  aria-multiselectable="true"
  aria-activedescendant={items.length ? `series-item-${active}` : undefined}
  tabindex="0"
  bind:this={scroller}
  bind:clientHeight={height}
  onscroll={(event) => (scrollTop = event.currentTarget.scrollTop)}
  {onkeydown}
  {ondragover}
  {ondrop}
  {ondragleave}
>
  <div class="rows" role="presentation" style:height="{items.length * ROW}px">
    {#each rendered as { item, index } (item.path)}
      {const isOn = $derived(!series.off.has(item.path))}
      {const folder = $derived(folderOf(item.path))}
      <!-- Pas de `tabindex` : un appui donnerait le focus à la ligne, qui le rendrait à la liste, et Chrome abandonnerait alors le glisser. -->
      <!-- svelte-ignore a11y_click_events_have_key_events, a11y_interactive_supports_focus (clavier et focus tenus par la liste) -->
      <div
        role="option"
        id="series-item-{index}"
        aria-selected={isOn}
        aria-setsize={items.length}
        aria-posinset={index + 1}
        class={['row', { off: !isOn, here: index === active, cut: cut === item.path, dragged: dragged === item.path, [over?.side ?? '']: over?.path === item.path && dragged !== item.path }]}
        style:transform="translateY({index * ROW}px)"
        draggable="true"
        ondragstart={(event) => ondragstart(event, item)}
        ondragend={stop}
        onclick={() => toggle(item)}
        oncontextmenu={(event) => {
          event.preventDefault()
          openMenu(item)
        }}
      >
        <span class={['tick', { on: isOn }]}>{#if isOn}<Icon name="check" small />{/if}</span>
        <span class="method"><Method method={item.method} /></span>
        <span class="name" title={item.name}>{item.name}</span>
        {#if cut === item.path}<span class="sr">, {t('ui.tree.cut')}</span>{/if}
        {#if folder}<span class="folder"><span class="sr">, </span>{folder}</span>{/if}
        <span class="push"></span>
        {#each item.tags as tag (tag)}<span class="tag"><span class="sr">, </span>{tag}</span>{/each}
        {#if item.tested}<span class="tested"><span class="sr">, </span>{t('ui.series.tested')}</span>{/if}
        {#if item.failure}<span class="bad" title={failureText(item.failure)}><Icon name="alert" small /><span class="sr">, {t('ui.tree.unreadable')}</span></span>{/if}
        <!-- Hors du clavier, qui a Alt et les flèches : un clic donne les mêmes gestes à qui ne peut pas glisser. -->
        <!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_static_element_interactions -->
        <span
          class="grip"
          aria-hidden="true"
          title={t('ui.table.move_hint')}
          onclick={(event) => {
            event.stopPropagation()
            openMenu(item)
          }}><Icon name="grip" /></span
        >
      </div>
    {/each}
  </div>
</div>
<div class="label" bind:this={label} aria-hidden="true"></div>

<style>
  .scroller { flex: 1 0 0; min-height: 112px; overflow: auto; contain: strict }
  .rows { position: relative }
  .row { position: absolute; top: 0; left: 0; right: 0; display: flex; align-items: center; gap: var(--s3); height: 28px; padding: 0 4px 0 14px; white-space: nowrap; cursor: default; user-select: none }
  .row:hover { background: var(--bg3) }
  .scroller:focus-visible .here { background: var(--bg4); box-shadow: inset 3px 0 0 var(--env-line) }
  .off { color: var(--text3) }
  /* Même dessin que les vraies cases : une option de liste ne peut pas en contenir une. */
  .tick { display: grid; place-items: center; flex: none; width: 16px; height: 16px; border: 1px solid var(--edge-strong); border-radius: var(--r1); background: var(--bg2); color: var(--bg2) }
  .tick.on { background: var(--text2); border-color: var(--text2) }
  .tick :global(svg) { width: 12px; height: 12px; stroke-width: 2.4 }
  .method { display: flex; flex: none; width: 46px }
  .name { flex: 0 1 auto; min-width: 0; overflow: hidden; text-overflow: ellipsis; unicode-bidi: isolate }
  .folder { flex: 0 1000 auto; min-width: 0; overflow: hidden; text-overflow: ellipsis; color: var(--text3); font-size: var(--t2); unicode-bidi: isolate }
  .tag { flex: none; max-width: 90px; overflow: hidden; text-overflow: ellipsis; padding: 1px 6px; border: 1px solid var(--edge); border-radius: var(--r1); color: var(--text2); font-size: var(--t1); line-height: 1.4 }
  .tested { flex: none; color: var(--text2); font-size: var(--t2) }
  .grip { display: grid; place-items: center; flex: none; width: 26px; height: 26px; border-radius: var(--r1); color: var(--text3); cursor: grab }
  .grip:hover { background: var(--bg4); color: var(--text) }
  .cut { outline: 1px dashed var(--edge-strong); outline-offset: -2px; font-style: italic }
  .dragged { opacity: .55 }
  .before::after, .after::after { content: ''; position: absolute; z-index: 1; left: 14px; right: 6px; height: 2px; background: var(--env-line); pointer-events: none }
  .before::after { top: -1px }
  .after::after { bottom: -1px }
  .label { position: fixed; top: -100px; left: 0; padding: 4px 10px; background: var(--bg4); color: var(--text); border: 1px solid var(--edge-strong); border-radius: var(--r2); white-space: nowrap }
  /* Étroit : le nom d'abord. */
  @container (max-width: 470px) { .tested { display: none } .tag { max-width: 56px } }
  @media (forced-colors: active) { .row { outline: none } .tick.on { background: CanvasText; color: Canvas; forced-color-adjust: none } .scroller:focus-visible .here { outline: 2px solid Highlight; outline-offset: -2px } }
</style>
