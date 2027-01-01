<script lang="ts">
  import { onDestroy, untrack } from 'svelte'
  import Button from '../components/Button.svelte'
  import Dialog from '../components/Dialog.svelte'
  import Icon from '../components/Icon.svelte'
  import Keys from '../components/Keys.svelte'
  import Method from '../components/Method.svelte'
  import type { RequestFile } from '../lib/api'
  import type { IconName } from '../lib/icons'
  import { type Key, t } from '../lib/i18n.svelte'
  import { keysOf, type Shortcut } from '../lib/shortcuts'
  import { openCurl, send } from '../lib/state/actions'
  import { useWorkspace } from '../lib/state/context'
  import type { OpenDocument } from '../lib/state/documents.svelte'
  import { Importing, startImport } from '../lib/state/importing.svelte'
  import { createCollection, openCollection } from '../lib/state/items'

  let { isFirst }: { isFirst: boolean } = $props()
  const ws = useWorkspace()
  let typed = $state('')
  /** Sans onglet tant que rien n'est envoyé : l'aperçu vient de Rust, comme pour toute requête. */
  let doc = $state.raw<OpenDocument | null>(null)
  const creating = untrack(() => (isFirst ? create() : null))
  const isCurl = $derived(/^\s*curl\s/i.test(typed))
  const preview = $derived(doc && !isCurl ? ws.contexts.of(doc.id).preview : null)
  const path = $derived(preview?.address && (preview.address.replace(/^\w+:\/\/[^/?]*/, '') || '/'))
  const host = $derived(preview?.headers.find((header) => header.name === 'Host')?.value ?? '')
  const others = $derived(preview?.headers.filter((header) => header.name !== 'Host') ?? [])

  async function create(): Promise<OpenDocument | null> {
    const received = await ws.attempt(ws.api.docNew({ collection: null }))
    if (!received) return null
    doc = ws.documents.receive(received)
    void ws.contexts.refresh(doc)
    return doc
  }
  async function edit(text: string) {
    typed = text
    if (isCurl) return
    const target = await creating
    if (target) ws.documents.editValue<RequestFile>(target, (file) => ({ ...file, http: { ...file.http, url: typed.trim() } }))
  }

  async function submit(event: SubmitEvent) {
    event.preventDefault()
    if (!typed.trim()) return
    if (isCurl) {
      const opened = await openCurl(ws, typed)
      return opened?.isWhole && send(ws, {}, opened.doc)
    }
    const target = await creating
    if (!target) return
    isKept = true
    await ws.show(target)
    await send(ws, {}, target)
  }
  // Une adresse tapée puis abandonnée ne laisse pas de brouillon invisible.
  let isKept = false
  onDestroy(() => void (doc && !isKept && ws.documents.close(doc.id).catch(() => {})))

  let guiding = $state(false)
  let preparing = $state(false)

  async function example() {
    if (preparing) return
    preparing = true
    const plan = await ws.attempt(ws.api.examplePlan())
    preparing = false
    if (!guiding || !plan) return
    guiding = false
    ws.sheet = { kind: 'import', importing: new Importing(ws, plan, { collection: null, parent: '' }) }
  }

  const STARTS: Array<{ icon: IconName; title: Key; text: Key; shortcut?: Shortcut; run: () => unknown }> = [
    { icon: 'collection', title: 'ui.guide.title', text: 'ui.guide.hint', run: () => (guiding = true) },
    { icon: 'open', title: 'ui.collection.open', text: 'ui.home.open_text', shortcut: 'open', run: () => openCollection(ws) },
    { icon: 'download', title: 'ui.import.file', text: 'ui.import.file_text', run: () => startImport(ws) },
    { icon: 'plus', title: 'ui.collection.create', text: 'ui.home.create_text', run: () => createCollection(ws) },
  ]
  const KEYBOARD: Array<[Shortcut, Key]> = [
    ['send', 'ui.action.send'],
    ['search', 'ui.palette.open'],
    ['environment', 'ui.environment.change_short'],
    ['save', 'ui.action.save'],
    ['layout', 'ui.help.layout_long'],
    ['nextPane', 'ui.help.next_pane'],
    ['settings', 'ui.settings.title'],
  ]
</script>

<div class="home" data-zone="home">
  <div class="column">
    {#if isFirst}
      <h1>{t('ui.home.title')}</h1>
      <form onsubmit={submit}>
        <div class="box">
          <span class="method"><Method method={preview?.method ?? 'GET'} /></span>
          <input class="mono" value={typed} aria-label={t('ui.home.address')} placeholder={t('ui.home.placeholder')} spellcheck="false" autocomplete="off" oninput={(event) => edit(event.currentTarget.value)} {@attach (node) => node.focus()} />
        </div>
        <button type="submit" class="send">{t('ui.action.send')} <Keys keys={['Enter']} /></button>
      </form>
      <div class="preview mono" role="note" aria-label={t('ui.home.preview')}>
        {#if isCurl}
          <p>{t('ui.home.curl')}</p>
        {:else}
          <p><Method method={preview?.method ?? 'GET'} /> {#if path}<span class="path">{path}</span>{:else}<i></i>{/if}</p>
          <p><span class="name">host</span>: {#if host}<span class="host">{host}</span>{:else}<i></i>{/if}</p>
          {#each others as header, i (i)}<p><span class="name">{header.name.toLowerCase()}</span>: {header.value}</p>{/each}
        {/if}
      </div>
      <div class="duo">
        <section>
          <h2>{t('ui.home.collections')}</h2>
          {#each STARTS as start (start.title)}
            <button type="button" class="start" onclick={start.run}>
              <Icon name={start.icon} /><span><b>{t(start.title)}</b><small>{t(start.text)}</small></span>{#if start.shortcut}<Keys keys={keysOf(start.shortcut)} />{/if}
            </button>
          {/each}
        </section>
        <section>
          <h2>{t('ui.home.keyboard')}</h2>
          <ul>{#each KEYBOARD as [shortcut, label] (shortcut)}<li>{t(label)}<Keys keys={keysOf(shortcut)} /></li>{/each}</ul>
        </section>
      </div>
    {:else}
      <h1>{t('ui.home.no_tab')}</h1>
      <p class="hint">{t('ui.home.no_tab_text')}</p>
      <div class="gestures">
        <Button icon="search" shortcut="search" onclick={() => (ws.isSearching = true)}>{t('ui.palette.open')}</Button>
        <Button icon="plus" onclick={() => createCollection(ws)}>{t('ui.collection.create')}</Button>
      </div>
    {/if}
  </div>
</div>

{#if guiding}
  <Dialog title={t('ui.guide.title')} icon="collection" onclose={() => (guiding = false)}>
    <ol>
      <li>{t('ui.guide.review')}</li>
      <li>{t('ui.guide.folder')}</li>
      <li>{t('ui.guide.send')}</li>
    </ol>
    <p>{t('ui.guide.privacy')}</p>
    {#snippet footer()}
      <Button onclick={() => (guiding = false)}>{t('ui.action.cancel')}</Button>
      <Button variant="strong" disabled={preparing} onclick={example}>{t('ui.guide.action')}</Button>
    {/snippet}
  </Dialog>
{/if}

<style>
  ol { padding-left: 1.5em }
  ol li { list-style: decimal; padding: 8px 0 }
  ol li::marker { color: var(--env-text); font-weight: 600 }
  .home { height: 100%; overflow: auto; background: var(--bg2); border-top: 1px solid var(--edge); padding: clamp(28px, 14%, 126px) 48px 40px }
  .column { max-width: 880px; margin: 0 auto }
  h1 { font-size: var(--t5); margin-bottom: 14px }
  .hint { margin-bottom: 16px; color: var(--text2) }
  .gestures { display: flex; flex-wrap: wrap; gap: var(--s3) }
  form { display: flex; gap: var(--s3) }
  .box { flex: 1; min-width: 0; height: 40px }
  .box input { font-size: var(--t4) }
  .method { display: flex; align-items: center; align-self: stretch; padding: 0 6px 0 10px; border-right: 1px solid var(--rule) }
  .method :global(span) { font-size: var(--t3) }
  .send { display: flex; align-items: center; justify-content: center; gap: var(--s3); min-width: 132px; height: 40px; padding: 0 12px; background: var(--env); color: var(--env-ink); border: 1px solid var(--env-line); border-radius: var(--r2); font-weight: 700 }
  .send:hover { text-decoration: underline; text-underline-offset: 3px }
  .send:focus-visible { outline-offset: 2px }
  .send :global(kbd) { color: inherit; border-color: currentColor }
  /* Cinq rangées dès le début : la demande, `host` et les trois en-têtes que Rust ajoute toujours. Rien ne descend ensuite. */
  .preview { min-height: calc(5 * 22px + 24px); margin-top: 12px; padding: 12px 16px; border-left: 3px solid var(--env-line); background: var(--bg3); font-size: var(--t3); line-height: 22px; overflow-wrap: anywhere }
  .preview :global(p > span:first-child) { font-size: inherit }
  .path { color: var(--string) }
  .host { color: var(--env-text) }
  .name { color: var(--key) }
  .preview i { display: inline-block; width: 180px; height: 0; border-bottom: 2px dotted var(--edge-strong); vertical-align: middle }
  .duo { display: grid; grid-template-columns: minmax(0, 1.5fr) minmax(0, 1fr); gap: 48px; margin-top: 36px }
  h2 { font-size: var(--t3); color: var(--text2); font-weight: 500; padding-bottom: 6px; border-bottom: 1px solid var(--rule) }
  .start { display: grid; grid-template-columns: 28px 1fr auto; align-items: center; width: 100%; padding: 9px 6px; text-align: left; border-bottom: 1px solid var(--rule) }
  .start:hover { background: var(--bg3) }
  .start > :global(svg) { color: var(--env-text) }
  .start b { font-weight: 600; display: block }
  .start small { font-size: var(--t2); color: var(--text2); white-space: normal }
  ul li { display: flex; justify-content: space-between; align-items: center; height: 30px; border-bottom: 1px solid var(--rule); color: var(--text2) }
</style>
