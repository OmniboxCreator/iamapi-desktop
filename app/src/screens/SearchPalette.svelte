<script lang="ts">
  import { tick } from 'svelte'
  import Dialog from '../components/Dialog.svelte'
  import Icon from '../components/Icon.svelte'
  import Keys from '../components/Keys.svelte'
  import Method from '../components/Method.svelte'
  import type { CollectionId, RelPath } from '../lib/api'
  import { environmentLook } from '../lib/color'
  import { focusDocument } from '../lib/focus'
  import type { IconName } from '../lib/icons'
  import { type Key, plural, t } from '../lib/i18n.svelte'
  import { keysOf, labels } from '../lib/shortcuts'
  import { newRequest, openText, selectEnvironment, toggleLayout } from '../lib/state/actions'
  import { useWorkspace } from '../lib/state/context'
  import { lastImport, showLastImport, startImport } from '../lib/state/importing.svelte'
  import { createCollection, createItem } from '../lib/state/items'
  import { showCookies, showSettings } from '../lib/state/sheets'
  import { plain } from '../lib/tree'

  const ws = useWorkspace()
  type Found = { group: Key; verb: Key; label: string; where: string; search: string; method?: string; icon?: IconName; run: () => unknown }
  /** Assez pour choisir ; affiner la recherche vaut mieux que défiler. */
  const LIMIT = 50
  let query = $state('')
  let selected = $state(0)
  let list: HTMLElement

  const requests = $derived(
    ws.collections.flatMap((collection): Array<Found> => {
      const names: Array<string> = []
      return (ws.trees.get(collection.id) ?? []).flatMap((node) => {
        names.length = node.depth - 1
        if (node.kind === 'folder') {
          names[node.depth - 1] = node.name
          return []
        }
        const where = [collection.name, ...names].join(' / ')
        return { group: 'ui.palette.requests', verb: 'ui.palette.open_do', label: node.name, where, method: node.method, search: plain(`${node.method} ${node.name} ${node.address} ${where}`), run: () => open(collection.id, node.path) }
      })
    }),
  )
  const others = $derived.by((): Array<Found> => {
    const theme = (id: 'dark' | 'light' | 'system', key: Key): Found => ({ group: 'ui.palette.actions', verb: 'ui.palette.apply', label: t('ui.palette.theme', { name: t(key) }), where: '', icon: id, search: '', run: () => ws.saveSettings({ theme: id }) })
    const found: Array<Found> = [
      ...(ws.collection?.environments ?? []).map((environment): Found => ({
        group: 'ui.palette.environments',
        verb: 'ui.palette.switch',
        label: t('ui.palette.environment', { name: environment.name }),
        where: environment.address ?? '',
        icon: environmentLook(environment, ws.scheme).icon,
        search: '',
        run: () => selectEnvironment(ws, environment.path),
      })),
      ...(ws.collection?.environments ?? []).map((environment): Found => ({
        group: 'ui.palette.actions',
        verb: 'ui.palette.open_do',
        label: t('ui.palette.edit_environment', { name: environment.name }),
        where: ws.collection!.name,
        icon: 'edit',
        search: '',
        run: () => open(ws.collection!.id, environment.path),
      })),
      ...ws.collections.filter(({ state }) => state.type !== 'unreachable').map((collection): Found => ({
        group: 'ui.palette.actions',
        verb: 'ui.palette.open_do',
        label: t('ui.palette.edit_collection', { name: collection.name }),
        where: '',
        icon: 'collection',
        search: '',
        run: () => open(collection.id, ''),
      })),
      ...(ws.collection ? [{ group: 'ui.palette.actions', verb: 'ui.action.create', label: t('ui.item.new_environment'), where: ws.collection.name, icon: 'server', search: '', run: () => createItem(ws, ws.collection!.id, '', 'environment') } satisfies Found] : []),
      ...(ws.doc?.path != null && ws.doc.content.type === 'value' ? [{ group: 'ui.palette.actions', verb: 'ui.palette.open_do', label: t('ui.text.open'), where: ws.doc.name, icon: 'edit', search: '', run: () => openText(ws, ws.doc!) } satisfies Found] : []),
      { group: 'ui.palette.actions', verb: 'ui.action.create', label: t('ui.request.new'), where: labels(keysOf('new')).join(' '), icon: 'plus', search: '', run: () => newRequest(ws) },
      { group: 'ui.palette.actions', verb: 'ui.action.create', label: t('ui.collection.create'), where: t('ui.home.create_text'), icon: 'collection', search: '', run: () => createCollection(ws) },
      { group: 'ui.palette.actions', verb: 'ui.palette.toggle', label: t('ui.help.layout_long'), where: labels(keysOf('layout')).join(' '), icon: 'responseBottom', search: '', run: () => toggleLayout(ws) },
      { group: 'ui.palette.actions', verb: 'ui.palette.open_do', label: t('ui.settings.title'), where: labels(keysOf('settings')).join(' '), icon: 'settings', search: '', run: () => showSettings(ws) },
      { group: 'ui.palette.actions', verb: 'ui.palette.open_do', label: t('ui.advice.proxy_settings_do'), where: t('ui.settings.title'), icon: 'server', search: '', run: () => showSettings(ws, 'proxy') },
      { group: 'ui.palette.actions', verb: 'ui.palette.open_do', label: t('ui.cookies.title'), where: labels(keysOf('cookies')).join(' '), icon: 'cookie', search: '', run: () => showCookies(ws) },
      { group: 'ui.palette.actions', verb: 'ui.palette.open_do', label: t('ui.import.file'), where: t('ui.import.file_text'), icon: 'download', search: '', run: () => startImport(ws) },
      ...(lastImport(ws) ? [{ group: 'ui.palette.actions', verb: 'ui.palette.open_do', label: t('ui.import.last'), where: '', icon: 'note', search: '', run: () => showLastImport(ws) } satisfies Found] : []),
      theme('dark', 'ui.theme.dark'),
      theme('light', 'ui.theme.light'),
      theme('system', 'ui.theme.system'),
    ]
    return found.map((entry) => ({ ...entry, search: plain(`${t(entry.group)} ${entry.label}`) }))
  })
  const results = $derived.by(() => {
    const words = plain(query).split(/\s+/).filter(Boolean)
    const matches = (found: Found) => words.every((word) => found.search.includes(word))
    return [...requests.filter(matches).slice(0, LIMIT), ...others.filter(matches)]
  })
  const announce = () => ws.dialogs.announce(results.length ? plural('ui.count.results', results.length) : t('ui.palette.nothing'))
  const close = () => (ws.isSearching = false)
  async function open(collection: CollectionId, path: RelPath) {
    if (!(await ws.open(collection, path, false))) return
    await tick()
    focusDocument()
  }

  function choose(index: number) {
    const found = results[index]
    if (!found) return
    close()
    void found.run()
  }
  function onkeydown(event: KeyboardEvent) {
    const step = { ArrowDown: 1, ArrowUp: -1 }[event.key]
    if (step && results.length) selected = (selected + step + results.length) % results.length
    else if (event.key === 'Enter') choose(selected)
    else return
    event.preventDefault()
    event.stopPropagation()
  }
  $effect(() => {
    list.querySelector(`#found-${selected}`)?.scrollIntoView({ block: 'nearest' })
  })
</script>

<Dialog size="wide" label={t('ui.palette.open')} onclose={close}>
  <div class="entry">
    <Icon name="search" />
    <input
      data-first
      type="text"
      role="combobox"
      aria-expanded={results.length > 0}
      aria-controls="found"
      aria-activedescendant={results.length ? `found-${selected}` : undefined}
      aria-label={t('ui.palette.label')}
      placeholder={t('ui.palette.placeholder')}
      spellcheck="false"
      autocomplete="off"
      bind:value={query}
      oninput={() => {
        selected = 0
        announce()
      }}
      {onkeydown}
    />
    <Keys keys={['Escape']} />
  </div>
  {#if !results.length}<p>{t('ui.palette.nothing')}</p>{/if}
  <div bind:this={list} class="list" id="found" role="listbox" aria-label={t('ui.palette.results')} tabindex="-1" hidden={!results.length}>
    {#each results as found, i (i)}
      {#if found.group !== results[i - 1]?.group}<div class="group" role="presentation">{t(found.group)}</div>{/if}
      <!-- svelte-ignore a11y_click_events_have_key_events (clavier géré par le champ) -->
      <div class="option" role="option" id="found-{i}" tabindex="-1" aria-selected={i === selected} onclick={() => choose(i)}>
        <span class="kind">{#if found.icon}<Icon name={found.icon} />{:else}<Method method={found.method ?? ''} />{/if}</span>
        <span class="label">{found.label}</span><span class="where">{found.where}</span>
      </div>
    {/each}
  </div>
  <footer>
    <span><Keys keys={['↑', '↓']} isSpoken /> {t('ui.palette.choose')}</span>
    <span><Keys keys={['Enter']} isSpoken /> {t(results[selected]?.verb ?? 'ui.palette.open_do')}</span>
  </footer>
</Dialog>

<style>
  .entry { flex: none; display: flex; align-items: center; gap: 10px; padding: 0 14px; height: 46px; border-bottom: 1px solid var(--rule) }
  .entry > :global(svg) { color: var(--text3) }
  .entry:focus-within { box-shadow: inset 0 -2px 0 var(--focus) }
  input { flex: 1; height: 100%; background: none; border: 0; font-size: var(--t4) }
  input:focus-visible { outline: none }
  .list { min-height: 0; max-height: 392px; overflow: auto; padding: 4px }
  .list[hidden] { display: none }
  .group { padding: 8px 10px 3px; font-size: var(--t2); color: var(--text3) }
  .option { display: flex; align-items: center; gap: var(--s3); height: 30px; padding: 0 10px; border-radius: var(--r1); cursor: pointer; white-space: nowrap }
  .option[aria-selected='true'] { background: var(--bg4); box-shadow: inset 3px 0 0 var(--env-line) }
  .kind { width: 50px; flex: none; color: var(--text2) }
  .where { margin-left: auto; padding-left: var(--s4); color: var(--text2); font-size: var(--t2); overflow: hidden; text-overflow: ellipsis }
  .label { flex: none; max-width: 70%; overflow: hidden; text-overflow: ellipsis }
  p { padding: 14px; color: var(--text2) }
  footer { flex: none; display: flex; gap: var(--s5); padding: 7px 14px; border-top: 1px solid var(--rule); font-size: var(--t2); color: var(--text2) }
  footer span { display: flex; align-items: center; gap: 5px }
</style>
