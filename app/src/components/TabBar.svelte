<script lang="ts">
  import { type Snippet, tick } from 'svelte'
  import { t } from '../lib/i18n.svelte'
  import type { Tab } from '../lib/api'
  import { environmentLook } from '../lib/color'
  import type { IconName } from '../lib/icons'
  import { useWorkspace } from '../lib/state/context'
  import Icon from './Icon.svelte'
  import Method from './Method.svelte'

  /** `after` : ce qui suit le dernier onglet. */
  let { after }: { after: Snippet } = $props()
  const ws = useWorkspace()
  const { tabs } = ws
  let list: HTMLElement
  let all: HTMLElement
  let width = $state(0)

  /**
   * Barre serrée : un nom ne tient pas ; trop pleine : un menu montre tous les onglets. Mesuré comme dans la maquette,
   * barre desserrée et menu caché, quand la place ou les onglets changent. Ni l'un ni l'autre ne changent `width` :
   * une mesure qui dépendrait de son propre résultat ferait osciller la barre à chaque image.
   */
  $effect(() => {
    void [width, tabs.list, tabs.active, modified]
    all.hidden = true
    list.classList.remove('tight')
    const isCut = [...list.querySelectorAll('.name')].some((name) => name.scrollWidth > name.clientWidth)
    list.classList.toggle('tight', isCut)
    all.hidden = list.scrollWidth <= list.clientWidth + 1
    list.querySelector('[aria-selected=true]')?.parentElement?.scrollIntoView({ block: 'nearest', inline: 'nearest' })
  })

  const isModified = (tab: Tab) => ws.documents.get(tab.doc)?.isModified ?? false
  /** « modifiée » pour une requête ; un dossier ou un environnement prend une tournure sans genre. */
  const isRequest = (tab: Tab) => (ws.documents.get(tab.doc)?.kind ?? 'request') === 'request'
  const modifiedText = (tab: Tab) => (isRequest(tab) ? t('ui.tab.modified') : t('ui.tab.unsaved'))
  const modified = $derived(tabs.list.filter(isModified).length)
  /** Deux onglets de même nom se distinguent par leur dossier, même jamais lus. */
  const place = (tab: Tab) => (tabs.list.filter((other) => other.name === tab.name).length === 1 ? '' : (ws.crumbs(tab).at(-2) ?? ''))
  /** Ni méthode ni protocole : dossier, collection ou environnement se reconnaît à son icône. */
  function iconOf({ doc, path }: Tab): IconName | null {
    if (path === '') return 'collection'
    const environment = ws.collections.flatMap((collection) => (path && ws.documents.get(doc)?.kind !== 'folder' ? collection.environments : [])).find((other) => other.path === path)
    if (environment) return environmentLook(environment, ws.scheme).icon
    return path && !path.endsWith('.yml') ? 'folder' : null
  }

  /** Le focus suit tout de suite : après la lecture du document, l'utilisateur serait peut-être déjà ailleurs. */
  async function activate(doc: string) {
    void ws.activate(doc)
    await tick()
    list.querySelector<HTMLElement>('[aria-selected=true]')?.focus()
  }

  function onkeydown(event: KeyboardEvent) {
    const at = tabs.list.findIndex((tab) => tab.doc === tabs.active)
    const count = tabs.list.length
    const moves: Record<string, number> = { ArrowRight: (at + 1) % count, ArrowLeft: (at - 1 + count) % count, Home: 0, End: count - 1 }
    const next = tabs.list[moves[event.key] ?? -1]
    const isMenu = event.key === 'ContextMenu' || (event.shiftKey && event.key === 'F10')
    if (next) void activate(next.doc)
    else if (event.key === 'Delete' && tabs.active) void ws.close(tabs.active)
    else if (isMenu && tabs.active) openMenu(tabs.active, event.target as HTMLElement)
    else return
    event.preventDefault()
  }

  function openMenu(doc: string, anchor: HTMLElement) {
    const items = [
      { id: 'close', label: t('ui.tab.close'), keys: ['Control', 'W'] },
      { id: 'others', label: t('ui.tab.close_others') },
    ]
    const closeOthers = async () => {
      for (const tab of tabs.list.filter((other) => other.doc !== doc)) if (!(await ws.close(tab.doc))) return
    }
    ws.popups.open({ anchor, label: t('ui.tab.menu'), items, pick: (id) => (id === 'close' ? ws.close(doc) : closeOthers()) })
  }

  function showAll(event: MouseEvent) {
    ws.popups.open({
      anchor: event.currentTarget as HTMLElement,
      label: t('ui.tab.all'),
      items: tabs.list.map((tab) => ({ id: tab.doc, label: tab.name, method: tab.method || undefined, icon: iconOf(tab) ?? undefined, checked: tab.doc === tabs.active, hint: isModified(tab) ? modifiedText(tab) : place(tab) })),
      pick: activate,
    })
  }

</script>

<div class="room" bind:clientWidth={width}>
  <div
    bind:this={list}
    class="tabs"
    role="tablist"
    aria-label={t('ui.tab.label')}
    tabindex="-1"
    data-zone="tabs"
    {onkeydown}
    onwheel={(event) => (list.scrollLeft += event.deltaY)}
  >
    {#each tabs.list as tab (tab.doc)}
      {const isDirty = $derived(isModified(tab))}
      <div
        class={['tab', { active: tab.doc === tabs.active, modified: isDirty }]}
        role="presentation"
        title={ws.crumbs(tab).join(' / ')}
        onauxclick={(event) => event.button === 1 && ws.close(tab.doc)}
        oncontextmenu={(event) => {
          event.preventDefault()
          openMenu(tab.doc, event.currentTarget)
        }}
      >
        <button type="button" role="tab" class="pick" id="tab-{tab.doc}" aria-selected={tab.doc === tabs.active} aria-controls="panel" aria-keyshortcuts="Delete" tabindex={tab.doc === tabs.active ? 0 : -1} onclick={() => activate(tab.doc)} ondblclick={() => tabs.keep(tab.doc)}>
          {#if tab.method}<Method method={tab.method} />{:else if iconOf(tab)}<Icon name={iconOf(tab)!} small />{/if}
          <span class={['name', { temporary: tab.temporary }]}>{tab.name}</span>
          {#if place(tab)}<span class="place">{place(tab)}</span>{/if}
          {#if isDirty}<span class="sr">, {modifiedText(tab)}</span>{/if}
        </button>
        <!-- Hors de l'ordre de tabulation : Suppr ferme l'onglet au clavier. -->
        <button type="button" class="close" tabindex="-1" aria-hidden="true" title={isDirty ? (isRequest(tab) ? t('ui.tab.close_modified') : t('ui.tab.close_unsaved')) : t('ui.tab.close')} onclick={() => ws.close(tab.doc)}><span class="dot"></span><Icon name="close" /></button>
      </div>
    {/each}
  </div>
  <button bind:this={all} type="button" class="all" hidden aria-haspopup="menu" title={t('ui.tab.all')} onclick={showAll}><span class="sr">{t('ui.tab.all')}, </span>{tabs.list.length}<Icon name="down" /></button>
  {@render after()}
</div>

<style>
  .room { display: flex; flex: 1 1 0; min-width: 0 }
  .tabs { display: flex; min-width: 0; overflow-x: auto; scrollbar-width: none; border-left: 1px solid var(--edge) }
  .tabs:empty { border: 0 }
  .tab { position: relative; display: flex; align-items: center; flex: 0 1 auto; min-width: 130px; max-width: 240px; border-right: 1px solid var(--edge); color: var(--text2); user-select: none }
  .tab:hover { background: var(--bg1); color: var(--text) }
  .active { background: var(--bg3); color: var(--text) }
  /* L'onglet actif garde toujours son nom entier. */
  .tabs:global(.tight) .active { flex-shrink: 0 }
  /* Barre serrée : la croix des onglets inactifs passe par-dessus le nom, au survol seulement. */
  .tabs:global(.tight) .tab:not(.active, .modified) .pick { padding-right: var(--s3) }
  .tabs:global(.tight) .tab:not(.active, .modified) .close { position: absolute; right: 2px; margin: 0; background: var(--bg1); visibility: hidden }
  .tabs:global(.tight) .tab:hover .close { visibility: visible !important }
  .active:hover { background: var(--bg3) }
  .active::before { content: ''; position: absolute; inset: 0 0 auto; height: 2px; background: var(--env-line) }
  .pick { display: flex; align-items: center; gap: var(--s3); height: 100%; min-width: 0; flex: 1; padding: 0 2px 0 var(--s4) }
  .name { overflow: hidden; text-overflow: ellipsis }
  .temporary { font-style: italic }
  .place { color: var(--text3); font-size: var(--t2); overflow: hidden; text-overflow: ellipsis }
  .close { display: grid; place-items: center; width: 24px; height: 24px; margin-right: 6px; border-radius: var(--r1); color: var(--text2) }
  .close:hover { background: var(--bg4); color: var(--text) }
  .close .dot { display: none }
  .modified .close:not(:hover) .dot { display: block }
  .modified .close:not(:hover) :global(svg) { display: none }
  .all[hidden] { display: none }
  .all { display: flex; align-items: center; gap: 2px; align-self: center; flex: none; height: 26px; margin: 0 -4px 0 6px; padding: 0 4px; border-radius: var(--r1); color: var(--text2); font: var(--t2)/1 var(--mono) }
  .all:hover { background: var(--bg4); color: var(--text) }
</style>
