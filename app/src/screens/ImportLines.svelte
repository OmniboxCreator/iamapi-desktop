<script lang="ts">
  import Icon from '../components/Icon.svelte'
  import type { ImportLine, ImportStatus } from '../lib/api'
  import { failureText, type Key, number, t } from '../lib/i18n.svelte'
  import type { IconName } from '../lib/icons'

  /**
   * Ce que devient chaque élément du fichier : une ligne chacun, dont seules les visibles sont dessinées, et le détail de
   * la ligne choisie dessous, en entier. Les noms viennent du fichier : du texte, isolé de ce qui l'entoure.
   */
  let { lines, isDone, id }: { lines: Array<ImportLine>; isDone: boolean; id: string } = $props()
  const ROW = 28
  const OVERSCAN = 8
  let scroller: HTMLElement
  let scrollTop = $state(0)
  let height = $state(0)
  /** Au départ, la première qui n'est pas reprise en entier : c'est elle qu'il faut lire. */
  let wanted = $state<number | null>(null)
  const active = $derived(Math.min(lines.length - 1, wanted ?? Math.max(0, lines.findIndex(({ status }) => status !== 'converted'))))
  const current = $derived(lines[active])

  const rendered = $derived.by(() => {
    const first = Math.max(0, Math.floor(scrollTop / ROW) - OVERSCAN)
    const last = Math.min(lines.length, Math.ceil((scrollTop + height) / ROW) + OVERSCAN)
    const part = lines.slice(first, last).map((line, i) => ({ line, index: first + i }))
    // La ligne choisie reste dans la page : un lecteur d'écran la suit par son identifiant.
    return current && (active < first || active >= last) ? [...part, { line: current, index: active }] : part
  })
  // Le détail décrit cette ligne : la liste s'ouvre dessus, sans quoi il semblerait venir de nulle part.
  let isPlaced = false
  $effect(() => {
    if (!height || isPlaced) return
    isPlaced = true
    if ((active + 1) * ROW > height) scroller.scrollTop = active * ROW - (height - ROW) / 2
  })
  const LOOKS: Record<ImportStatus, { icon: IconName; label: Key }> = {
    converted: { icon: 'check', label: 'ui.import.is_converted' },
    degraded: { icon: 'alert', label: 'ui.import.is_degraded' },
    ignored: { icon: 'close', label: 'ui.import.is_ignored' },
  }
  /** Dernier nom, puis les dossiers qui y mènent. */
  function parts(source: string): [name: string, folders: string] {
    const at = source.lastIndexOf(' / ')
    return at < 0 ? [source, ''] : [source.slice(at + 3), source.slice(0, at)]
  }

  function pick(index: number) {
    wanted = Math.min(lines.length - 1, Math.max(0, index))
    const top = wanted * ROW
    if (top < scroller.scrollTop) scroller.scrollTop = top
    else if (top + ROW > scroller.scrollTop + height) scroller.scrollTop = top + ROW - height
  }
  function onkeydown(event: KeyboardEvent) {
    const page = Math.max(1, Math.floor(height / ROW) - 1)
    const to = { ArrowDown: active + 1, ArrowUp: active - 1, PageDown: active + page, PageUp: active - page, Home: 0, End: lines.length - 1 }[event.key]
    if (to === undefined || event.ctrlKey || event.altKey) return
    event.preventDefault()
    pick(to)
  }
</script>

<div class="lines">
  <div
    class="scroller"
    role="listbox"
    aria-label={t('ui.import.lines')}
    aria-activedescendant={current ? `${id}-${active}` : undefined}
    tabindex="0"
    bind:this={scroller}
    bind:clientHeight={height}
    onscroll={(event) => (scrollTop = event.currentTarget.scrollTop)}
    {onkeydown}
  >
    <div class="rows" role="presentation" style:height="{lines.length * ROW}px">
      {#each rendered as { line, index } (index)}
        {const [name, folders] = $derived(parts(line.source))}
        {const look = $derived(LOOKS[line.status])}
        <!-- svelte-ignore a11y_click_events_have_key_events (clavier géré par la liste) -->
        <div role="option" id="{id}-{index}" tabindex="-1" aria-selected={index === active} aria-setsize={lines.length} aria-posinset={index + 1} class={['row', line.status]} style:transform="translateY({index * ROW}px)" onclick={() => pick(index)}>
          <Icon name={look.icon} small /><span class="sr">{t(look.label)}, </span>
          <span class="name">{name}</span>{#if folders}<span class="folders">{folders}</span>{/if}
          <span class="why">{#if line.reasons.length}{failureText(line.reasons[0]!)}{#if line.reasons.length > 1}<b>+{number(line.reasons.length - 1)}</b>{/if}{:else if line.renamed}{t('ui.import.renamed')}{/if}</span>
        </div>
      {/each}
    </div>
  </div>
  {#if current}
    <div class="detail">
      <p class="where"><b>{current.source}</b></p>
      <dl>
        <dt class={current.status}><Icon name={LOOKS[current.status].icon} small />{t(LOOKS[current.status].label)}</dt>
        <dd>
          {#if current.target}{t(isDone ? 'ui.import.created' : 'ui.import.will_create')} <span class="mono">{current.target}</span>{:else}{t(isDone ? 'ui.import.created_nothing' : 'ui.import.creates_nothing')}{/if}
          {#if current.renamed}<span class="fact">{t('ui.import.renamed_text')}</span>{/if}
          {#each current.reasons as reason, i (i)}<span class="fact">{failureText(reason)}</span>{/each}
        </dd>
      </dl>
    </div>
  {/if}
</div>

<style>
  .lines { flex: 1; min-height: 0; display: flex; flex-direction: column }
  .scroller { flex: 1; min-height: 112px; overflow: auto; contain: strict }
  .rows { position: relative }
  .row { position: absolute; top: 0; left: 0; right: 0; display: flex; align-items: center; gap: var(--s3); height: 28px; padding: 0 14px; white-space: nowrap; cursor: default }
  .row:hover { background: var(--bg3) }
  .row[aria-selected='true'] { background: var(--bg4); box-shadow: inset 3px 0 0 var(--env-line) }
  .name, .folders, .why { min-width: 0; overflow: hidden; text-overflow: ellipsis; unicode-bidi: isolate }
  .name { flex: 0 1 auto; max-width: 46% }
  .folders { flex: 0 2 auto; color: var(--text3); font-size: var(--t2) }
  .why b { margin-left: 6px; color: var(--text) }
  .why { flex: 1 1 0; text-align: right; color: var(--text2); font-size: var(--t2) }
  .converted > :global(svg) { color: var(--good) }
  .degraded > :global(svg) { color: var(--warn) }
  .ignored > :global(svg) { color: var(--bad) }
  .detail { flex: none; max-height: 190px; padding: 10px 14px; overflow: auto; border-top: 1px solid var(--rule); background: var(--bg3) }
  .where { overflow-wrap: anywhere }
  .where b { display: -webkit-box; overflow: hidden; -webkit-box-orient: vertical; -webkit-line-clamp: 3; line-clamp: 3; font-weight: 600; unicode-bidi: isolate }
  dl { display: grid; grid-template-columns: max-content minmax(0, 1fr); gap: 0 var(--s4); margin-top: 6px }
  dt { display: flex; align-items: center; gap: 6px; height: 20px }
  dd { color: var(--text2); line-height: 20px; overflow-wrap: anywhere }
  .mono { color: var(--text); font-size: var(--t2); unicode-bidi: isolate }
  .fact { display: block }
</style>
