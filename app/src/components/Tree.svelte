<script lang="ts">
  import { tick } from 'svelte'
  import { plural, t } from '../lib/i18n.svelte'
  import { isText } from '../lib/focus'
  import { useWorkspace } from '../lib/state/context'
  import { cutItem, duplicateItem, moveItem, pasteItem, renameItem, trashItem, uncut } from '../lib/state/items'
  import { TreeDrag } from '../lib/state/tree-drag.svelte'
  import { treeMenu } from '../lib/state/tree-menu'
  import { inAddress, plain, rowKey, type TreeRow, visibleRows } from '../lib/tree'
  import Button from './Button.svelte'
  import Icon from './Icon.svelte'
  import Method from './Method.svelte'
  import RenameField from './RenameField.svelte'

  let { filter, onclear }: { filter: string; onclear: () => void } = $props()
  const ws = useWorkspace()
  const { layout } = ws

  const ROW = 26
  const OVERSCAN = 8
  let active = $state('')
  let scrollTop = $state(0)
  let height = $state(0)
  let scroller: HTMLElement
  let label: HTMLElement
  /** Ligne dont le nom se tape. */
  let renaming = $state('')
  const drag = new TreeDrag(ws)

  const rows = $derived(visibleRows(ws.rows, layout.expanded, filter))
  const current = $derived(ws.doc?.collection && ws.doc.path !== null ? rowKey(ws.doc.collection, ws.doc.path) : '')
  const modified = $derived(new Set(ws.documents.all.filter((doc) => doc.isModified && doc.path !== null).map((doc) => rowKey(doc.collection ?? '', doc.path!))))
  const activeIndex = $derived.by(() => {
    const at = rows.findIndex((row) => row.key === active)
    if (at >= 0) return at
    return Math.max(0, filter.trim() ? firstMatch() : rows.findIndex((row) => row.key === current))
  })

  /** Portion rendue, plus la ligne active et celle qui glisse : ni le focus ni le geste ne finissent en sortant de l'écran. */
  const rendered = $derived.by(() => {
    const first = Math.max(0, Math.floor(scrollTop / ROW) - OVERSCAN)
    const last = Math.min(rows.length, Math.ceil((scrollTop + height) / ROW) + OVERSCAN)
    const part = rows.slice(first, last).map((row, i) => ({ row, index: first + i }))
    const dragged = drag.moved ? rows.findIndex((row) => row.key === drag.moved!.key) : -1
    for (const index of new Set([activeIndex, dragged])) if (rows[index] && (index < first || index >= last)) part.push({ row: rows[index], index })
    return part
  })

  const wanted = $derived(plain(filter.trim()))
  function firstMatch() {
    const at = rows.findIndex((row) => row.expanded === null && row.search.includes(wanted))
    return at >= 0 ? at : rows.findIndex((row) => row.expanded === null)
  }
  /** Morceaux du nom, avant, dans et après la recherche. */
  function parts(name: string): [string, string, string] {
    const at = wanted ? plain(name).indexOf(wanted) : -1
    return at < 0 ? [name, '', ''] : [name.slice(0, at), name.slice(at, at + wanted.length), name.slice(at + wanted.length)]
  }

  export const count = () => rows.filter((row) => row.expanded === null).length
  export const focusFirstMatch = () => focusRow(filter.trim() ? firstMatch() : activeIndex)
  export const openFirstMatch = () => {
    const row = rows[firstMatch()]
    if (row) pick(row, false)
  }

  /** Après un geste qui a relu l'arbre : le focus reste sur la même ligne, ou sur celle qui a pris sa place. */
  async function follow(key: string) {
    await tick()
    const at = rows.findIndex((row) => row.key === key)
    if (at >= 0) await focusRow(at)
  }
  async function followTo(row: TreeRow, path: string | null) {
    if (path !== null) await follow(rowKey(row.collection, path))
  }
  /** La ligne reprend le focus que tenait encore le champ ; un clic ailleurs l'a déjà donné à autre chose. */
  async function stopRenaming(row: TreeRow, path: string | null = null) {
    const isHere = scroller.contains(document.activeElement)
    renaming = ''
    if (isHere) await follow(rowKey(row.collection, path ?? row.path))
  }
  const rename = async (row: TreeRow, name: string) => stopRenaming(row, await renameItem(ws, row, name))
  async function trash(row: TreeRow) {
    const at = rows.findIndex((other) => other.key === row.key)
    // La suivante au même niveau ou au-dessus : le contenu d'un dossier part avec lui.
    const next = rows.slice(at + 1).find((other) => other.level <= row.level && other.collection === row.collection) ?? rows[at - 1]
    if ((await trashItem(ws, row)) && next) await follow(next.key)
  }
  const move = async (row: TreeRow, step: -1 | 1) => followTo(row, await moveItem(ws, row, step))
  const paste = async (row: TreeRow) => {
    const from = ws.cut?.collection ?? row.collection
    const path = await pasteItem(ws, row)
    if (path !== null) await follow(rowKey(from, path))
  }

  function toggle(row: TreeRow, isOpen = !row.expanded) {
    if (isOpen) layout.expanded.add(row.key)
    else layout.expanded.delete(row.key)
    layout.changed()
  }

  async function focusRow(index: number) {
    const row = rows[Math.min(rows.length - 1, Math.max(0, index))]
    if (!row) return
    active = row.key
    const top = rows.indexOf(row) * ROW
    if (top < scroller.scrollTop) scroller.scrollTop = top
    else if (top + ROW > scroller.scrollTop + height) scroller.scrollTop = top + ROW - height
    await tick()
    scroller.querySelector<HTMLElement>('[role=treeitem][tabindex="0"]')?.focus({ preventScroll: true })
  }

  function pick(row: TreeRow, isTemporary: boolean) {
    active = row.key
    if (row.kind === 'collection' && row.failure) void ws.retry(row.collection)
    else if (row.expanded !== null) toggle(row)
    else void ws.open(row.collection, row.path, isTemporary && ws.settings.temporaryTabs)
  }

  /** Ce qu'un dossier ou la collection transmet : un clic déplie, ce geste-là ouvre. */
  const edit = (row: TreeRow) => (row.expanded === null ? pick(row, false) : void ws.open(row.collection, row.path, false))

  function openMenu(row: TreeRow, anchor: HTMLElement) {
    active = row.key
    const items = treeMenu(ws, row, {
      open: () => pick(row, false),
      edit: () => edit(row),
      rename: () => (renaming = row.key),
      duplicate: () => duplicateItem(ws, row),
      paste: () => paste(row),
      up: () => move(row, -1),
      down: () => move(row, 1),
      trash: () => trash(row),
    })
    ws.popups.open({ anchor, label: t('ui.item.menu', { name: row.name }), items, pick: (id) => items.find((item) => item.id === id)?.run() })
  }

  const isMenuKey = (event: KeyboardEvent) => event.key === 'ContextMenu' || (event.shiftKey && event.key === 'F10')

  function keyActions(row: TreeRow, event: KeyboardEvent): (() => unknown) | undefined {
    if (isMenuKey(event)) return () => openMenu(row, event.target as HTMLElement)
    if (event.altKey) return { ArrowUp: () => move(row, -1), ArrowDown: () => move(row, 1), Enter: () => edit(row) }[event.key]
    if (event.ctrlKey) return row.path || event.key === 'v' ? { d: () => duplicateItem(ws, row), x: () => cutItem(ws, row), v: () => ws.cut && paste(row) }[event.key.toLowerCase()] : undefined
    const page = Math.max(1, Math.floor(height / ROW) - 1)
    const parent = rows.findLastIndex((other, i) => i < activeIndex && other.level < row.level)
    return {
      ArrowDown: () => focusRow(activeIndex + 1),
      ArrowUp: () => focusRow(activeIndex - 1),
      PageDown: () => focusRow(activeIndex + page),
      PageUp: () => focusRow(activeIndex - page),
      Home: () => focusRow(0),
      End: () => focusRow(rows.length - 1),
      ArrowRight: () => row.expanded !== null && (row.expanded ? focusRow(activeIndex + 1) : toggle(row, true)),
      ArrowLeft: () => (row.expanded && !wanted ? toggle(row, false) : parent >= 0 && focusRow(parent)),
      Enter: () => pick(row, false),
      ' ': () => pick(row, true),
      F2: () => (renaming = row.key),
      Delete: () => trash(row),
      ...(ws.cut ? { Escape: () => uncut(ws) } : wanted && { Escape: onclear }),
    }[event.key]
  }

  function onkeydown(event: KeyboardEvent) {
    const row = rows[activeIndex]
    if (!row || isText(event.target as Element)) return
    const action = keyActions(row, event) ?? (event.ctrlKey || event.altKey || event.key === '/' ? undefined : typeAhead(event.key))
    if (!action) return
    event.preventDefault()
    event.stopPropagation()
    action()
  }

  /** Ligne sous le pointeur : le repère se pose sur elle, jamais entre deux enfants de l'arbre. */
  function ondragover(event: DragEvent) {
    const y = event.clientY - scroller.getBoundingClientRect().top + scroller.scrollTop
    drag.move(event, rows[Math.floor(y / ROW)], (y % ROW) / ROW, scroller)
  }
  /** D'après la position : WebKit ne dit pas vers quoi le pointeur part, et Chrome l'envoie aussi en lâchant. */
  function ondragleave({ clientX, clientY }: DragEvent) {
    const { left, right, top, bottom } = scroller.getBoundingClientRect()
    if (clientX < left || clientX >= right || clientY < top || clientY >= bottom) drag.leave()
  }
  async function ondrop(event: DragEvent) {
    const { moved } = drag
    const path = await drag.drop(event)
    if (moved) await followTo(moved, path)
  }
  /** Marque de dépôt de cette ligne. */
  function markOf(key: string): string {
    const { over } = drag
    if (!over?.place) return ''
    if ('refused' in over.place) return over.key === key ? 'refused' : ''
    return over.place.on === key ? over.place.mark : ''
  }
  const stateOf = (row: TreeRow) => (row.kind === 'collection' ? ws.collections.find((collection) => collection.id === row.collection)?.state.type : undefined)

  /** Taper une lettre mène à la prochaine ligne qui commence par elle. */
  function typeAhead(key: string) {
    if (key.length !== 1) return undefined
    const order = [...rows.keys()].map((i) => (activeIndex + 1 + i) % rows.length)
    const next = order.find((i) => plain(rows[i]!.name).startsWith(plain(key)))
    return next === undefined ? undefined : () => focusRow(next)
  }
</script>

<!-- svelte-ignore a11y_no_static_element_interactions (au clavier : couper, coller, Alt et flèches) -->
<div class="scroller" ondragenter={ondragover} {ondragover} {ondrop} {ondragleave} bind:this={scroller} bind:clientHeight={height} onscroll={() => (scrollTop = scroller.scrollTop)}>
  <!-- Les lignes doivent être les enfants directs du rôle tree : WebKitGTK ignore ce rôle s'il trouve un autre
       élément entre les deux, même role="none". -->
  <div role="tree" aria-label={t('ui.tree.label')} tabindex="-1" class="rows" style:height="{rows.length * ROW}px" {onkeydown}>
    {#each rendered as { row, index } (row.key)}
      {const [before, found, after] = $derived(parts(row.name))}
      {const place = $derived(inAddress(row, wanted))}
      {const state = $derived(stateOf(row))}
      {const isCut = $derived(ws.cut !== null && rowKey(ws.cut.collection, ws.cut.path) === row.key)}
      <!-- svelte-ignore a11y_click_events_have_key_events (clavier géré par l'arbre) -->
      <div
        role="treeitem"
        class={['row', markOf(row.key), { collection: row.kind === 'collection', folder: row.kind === 'folder', here: row.key === current, cut: isCut, dragged: drag.moved?.key === row.key }]}
        aria-level={row.level}
        aria-posinset={row.position}
        aria-setsize={row.siblings.count}
        aria-expanded={row.expanded ?? undefined}
        aria-selected={row.key === current}
        tabindex={index === activeIndex ? 0 : -1}
        style:transform="translateY({index * ROW}px)"
        style:--indent="{(row.level - 1) * 16 + 12}px"
        draggable={row.path !== '' && renaming !== row.key}
        ondragstart={(event) => drag.start(row, event, label)}
        ondragend={() => drag.end()}
        onfocus={() => (active = row.key)}
        onclick={() => pick(row, true)}
        ondblclick={() => row.expanded === null && pick(row, false)}
        oncontextmenu={(event) => {
          event.preventDefault()
          openMenu(row, event.currentTarget)
        }}
      >
        {#each { length: row.level - 1 }, i (i)}<span class="guide"></span>{/each}
        {#if row.expanded === null}
          <span class="method"><Method method={row.method} /></span>
        {:else}
          <span class={['chevron', { open: row.expanded }]}><Icon name="right" /></span>
          <Icon name={row.kind === 'collection' ? 'collection' : 'folder'} />
        {/if}
        <!-- Sur le nom et non sur la ligne : une info-bulle égale au nom le ferait lire deux fois. -->
        {#if renaming === row.key}
          <RenameField name={row.name} label={t('ui.item.rename_title', { name: row.name })} onrename={(name) => rename(row, name)} oncancel={() => stopRenaming(row)} />
        {:else}
          <span class="name" title={row.name}>{before}{#if found}<mark>{found}</mark>{after}{/if}</span>
        {/if}
        {#if isCut}<span class="sr">, {t('ui.tree.cut')}</span>{/if}
        {#if place}<span class="address">{place[0]}<mark>{place[1]}</mark>{place[2]}</span>{/if}
        {#if state === 'unreachable'}
          <span class="end away"><span>{ws.retrying.has(row.collection) ? t('ui.unreachable.trying') : t('ui.tree.unreachable')}</span><Button variant="icon" icon="retry" label={t('ui.action.try_again')} tabindex={-1} onclick={(event) => {
            event.stopPropagation()
            void ws.retry(row.collection)
          }} /></span>
        {:else if state === 'copied' || state === 'renewed'}
          <span class="end warn" title={t('ui.identity.pending')}><Icon name="lock" small /><span class="sr">, {t('ui.identity.pending')}</span></span>
        {:else if row.failure}
          <span class="end bad"><Icon name="alert" small /><span class="sr">, {t('ui.tree.unreadable')}</span></span>
        {:else if modified.has(row.key)}
          <span class="end dot"></span><span class="sr">, {row.expanded === null ? t('ui.tab.modified') : t('ui.tab.unsaved')}</span>
        {:else if row.expanded !== null && ws.trees.has(row.collection)}
          <span class="end count" title={plural('ui.count.requests', row.count)}>{row.count}</span>
        {/if}
      </div>
    {/each}
  </div>
</div>
<div class="label" bind:this={label} aria-hidden="true"></div>

<style>
  .scroller { flex: 1; min-height: 80px; overflow: auto; contain: strict }
  .rows { position: relative }
  .row { position: absolute; top: 0; left: 0; right: 0; display: flex; align-items: center; height: var(--row); padding: 0 var(--s4); cursor: default; white-space: nowrap; user-select: none; color: var(--text2) }
  .row:hover { background: var(--bg3); color: var(--text) }
  .collection { color: var(--text); font-weight: 600 }
  .folder { color: var(--text) }
  .here { background: var(--bg4); color: var(--text) }
  .here::before { content: ''; position: absolute; inset: 0 auto 0 0; width: 3px; background: var(--env-line) }
  .label { position: fixed; top: -100px; left: 0; padding: 4px 10px; background: var(--bg4); color: var(--text); border: 1px solid var(--edge-strong); border-radius: var(--r2); white-space: nowrap }
  .cut { outline: 1px dashed var(--edge-strong); outline-offset: -2px; font-style: italic }
  .dragged { opacity: .55 }
  /* Dépôt : un trait là où l'élément se rangera, un cadre autour du dossier qui le reçoit, ou un refus. */
  .before::after, .after::after { content: ''; position: absolute; z-index: 1; left: var(--indent); right: 6px; height: 2px; background: var(--env-line); pointer-events: none }
  .before::after { top: -1px }
  .after::after { bottom: -1px }
  .inside { background: var(--env-tint); color: var(--text); box-shadow: inset 0 0 0 1px var(--env-line) }
  .refused, .refused:hover { background: var(--bad-tint); color: var(--bad); cursor: not-allowed }
  .away { display: flex; align-items: center; gap: 2px; margin-right: -6px; color: var(--warn); font-size: var(--t2); font-weight: 400 }
  .guide { width: 16px; align-self: stretch; flex: none; border-left: 1px solid var(--rule); margin-left: 7px; margin-right: -7px }
  .chevron { color: var(--text3); transition: transform var(--quick) }
  .chevron.open { transform: rotate(90deg) }
  .chevron + :global(svg) { margin: 0 7px 0 2px }
  .method { display: flex; width: 50px; flex: none; padding-left: 4px; margin-left: 7px }
  .name { overflow: hidden; text-overflow: ellipsis }
  .name:has(~ .dot, ~ .bad) { padding-right: 6px }
  .address { flex: 1 1 0; margin-left: 2px; overflow: hidden; text-overflow: ellipsis; font: var(--t1)/1.6 var(--mono); color: var(--text3) }
  mark { background: var(--env-tint); color: var(--env-text); border-radius: 2px; box-shadow: 0 0 0 1px var(--env-tint) }
  .end { flex: none; margin-left: auto }
  .count { padding-left: var(--s3); font: var(--t1)/1 var(--mono); color: var(--text3); font-weight: 400 }
  .dot { width: 7px; height: 7px }
</style>
