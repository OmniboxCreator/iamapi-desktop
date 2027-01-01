<script lang="ts">
  import { tick, untrack } from 'svelte'
  import Banner from './components/Banner.svelte'
  import Button from './components/Button.svelte'
  import Completion from './components/Completion.svelte'
  import Icon from './components/Icon.svelte'
  import Menu from './components/Menu.svelte'
  import Question from './components/Question.svelte'
  import Splitter from './components/Splitter.svelte'
  import Tip from './components/Tip.svelte'
  import type { Api } from './lib/api'
  import { failureOf } from './lib/api/failure'
  import { onCopy } from './lib/clipboard'
  import { paint } from './lib/color'
  import { isEditor, isText, keepFocus, movePane, zoneOf } from './lib/focus'
  import { failureText, language, number, t } from './lib/i18n.svelte'
  import { recognize, type Shortcut } from './lib/shortcuts'
  import { followCompletion } from './lib/state/completer.svelte'
  import { cancelSend, newRequest, saveActive, selectEnvironment, send, toggleLayout, zoom } from './lib/state/actions'
  import { provideWorkspace } from './lib/state/context'
  import { showEnvironments } from './lib/state/environments'
  import { openCollection } from './lib/state/items'
  import { nameHere } from './lib/state/naming'
  import { showCookies, showSettings } from './lib/state/sheets'
  import { TREE_WIDTH } from './lib/state/layout.svelte'
  import { Workspace } from './lib/state/workspace.svelte'
  import { followVariables } from './lib/tips'
  import BrokenPane from './screens/BrokenPane.svelte'
  import ConflictBanner from './screens/ConflictBanner.svelte'
  import ConflictView from './screens/ConflictView.svelte'
  import CookiesDialog from './screens/CookiesDialog.svelte'
  import CopyQuestion from './screens/CopyQuestion.svelte'
  import DocumentHead from './screens/DocumentHead.svelte'
  import EditVariable from './screens/EditVariable.svelte'
  import EnvironmentEditor from './screens/EnvironmentEditor.svelte'
  import ExtractVariable from './screens/ExtractVariable.svelte'
  import Home from './screens/Home.svelte'
  import ImportReport from './screens/ImportReport.svelte'
  import IssuesBanner from './screens/IssuesBanner.svelte'
  import RequestLine from './screens/RequestLine.svelte'
  import RequestPane from './screens/RequestPane.svelte'
  import ResponsePane from './screens/ResponsePane.svelte'
  import SaveDialog from './screens/SaveDialog.svelte'
  import SearchPalette from './screens/SearchPalette.svelte'
  import SeriesPane from './screens/SeriesPane.svelte'
  import SettingsDialog from './screens/SettingsDialog.svelte'
  import Sidebar from './screens/Sidebar.svelte'
  import StatusBar from './screens/StatusBar.svelte'
  import TextView from './screens/TextView.svelte'
  import TopBar from './screens/TopBar.svelte'
  import UnreachablePane from './screens/UnreachablePane.svelte'
  import VaultPrompt from './screens/VaultPrompt.svelte'

  let { api }: { api: Api } = $props()
  const ws = untrack(() => new Workspace(api))
  provideWorkspace(ws)
  const { layout, tabs, popups, dialogs } = ws

  const doc = $derived(ws.doc)
  /** Première ouverture : ni collection ni requête. */
  const isFirst = $derived(!ws.collections.length && !tabs.list.length)
  const isForm = $derived(doc?.content.type === 'value' && !doc.misshapen)
  const previousName = $derived.by(() => {
    const previous = ws.collection && ws.previousEnvironment.get(ws.collection.id)
    return ws.collection?.environments.find((environment) => environment.path === previous)?.name ?? t('ui.environment.none')
  })
  let zone = $state('')
  let isEditing = $state(false)
  let isFinding = $state(false)
  let isComparing = $state(false)
  let position = $state({ line: 0, column: 0 })
  let windowWidth = $state(0)
  let panesWidth = $state(0)
  let panesHeight = $state(0)

  // ---- Démarrage : les onglets d'abord, puis la première image, puis les fichiers.

  $effect(() => {
    void untrack(async () => {
      await ws.boot()
      await tick()
      requestAnimationFrame(() => void api.appReady())
      await ws.loadActive()
    })
    const stops = [followVariables(popups), followCompletion(ws.completer), keepFocus()]
    return () => {
      for (const stop of stops) stop()
    }
  })

  // ---- Thème, langue et couleur de l'environnement, portés par toute la page

  $effect(() => {
    const light = matchMedia('(prefers-color-scheme: light)')
    const follow = () => (ws.systemScheme = light.matches ? 'light' : 'dark')
    follow()
    light.addEventListener('change', follow)
    return () => light.removeEventListener('change', follow)
  })
  $effect(() => {
    document.documentElement.dataset.theme = ws.scheme
    document.documentElement.lang = language()
    paint(ws.look)(document.documentElement)
  })
  $effect(() => {
    if (doc && ws.contexts.of(doc.id).variables) untrack(() => ws.completer.arrived(document.activeElement))
  })
  $effect(() => {
    void tabs.active
    isComparing = false
    isFinding = false
  })

  // ---- Tailles : mêmes minimums que dans la feuille de style

  const PANE = { width: 340, height: 160 }
  /** En dessous, deux volets côte à côte et l'arbre ne tiennent plus : zoom de 200 % ou petite fenêtre. */
  const NARROW = 760
  const isNarrow = $derived(windowWidth <= NARROW)
  const isRight = $derived(layout.position === 'right' && !isNarrow)
  const treeWidth = $derived(layout.treeWidthIn(windowWidth))
  const treeMax = $derived(Math.max(TREE_WIDTH.min, Math.min(TREE_WIDTH.max, windowWidth - (isNarrow ? 1 : 2) * PANE.width - 1)))
  const TREE_SIZES = [TREE_WIDTH.min, TREE_WIDTH.usual, 360, TREE_WIDTH.max].map((value) => ({ value, label: `${value} px` }))
  const SHARES = [30, 40, 50, 60, 70].map((value) => ({ value, get label() { return t('ui.layout.share', { share: number(100 - value) }) } }))
  const shareMin = $derived(Math.min(50, (isRight ? PANE.width / Math.max(1, panesWidth) : PANE.height / Math.max(1, panesHeight)) * 100))
  let panes: HTMLElement | undefined = $state()

  function shareAt(event: PointerEvent) {
    const box = panes!.getBoundingClientRect()
    return isRight ? ((event.clientX - box.left) / box.width) * 100 : ((event.clientY - box.top) / box.height) * 100
  }
  function resize(change: () => void) {
    change()
    layout.changed()
  }

  // ---- Raccourcis

  /** Sans réponse à lire, rien ne s'ouvrirait, et Échap la fermerait avant d'arrêter quoi que ce soit. */
  function findInResponse() {
    if (!document.getElementById('response-body')) return
    ws.responseTab = 'body'
    isFinding = true
  }

  const ACTIONS: Record<Exclude<Shortcut, 'tab' | 'filter' | 'cancel'>, () => unknown> = {
    send: () => document.querySelector<HTMLFormElement>('[data-zone=home] form')?.requestSubmit() ?? send(ws),
    save: () => saveActive(ws),
    new: () => newRequest(ws),
    close: () => tabs.active && ws.close(tabs.active),
    environment: () => showEnvironments(ws, document.querySelector('#environment, footer .environment')),
    open: () => openCollection(ws),
    search: () => (ws.isSearching = true),
    find: findInResponse,
    findNext: findInResponse,
    findPrevious: findInResponse,
    variable: () => nameHere(ws),
    settings: () => showSettings(ws),
    cookies: () => showCookies(ws),
    nextPane: () => movePane(1),
    previousPane: () => movePane(-1),
    layout: () => toggleLayout(ws),
    zoomIn: () => zoom(ws, 1),
    zoomOut: () => zoom(ws, -1),
    zoomReset: () => zoom(ws, 0),
  }

  function onkeydown(event: KeyboardEvent) {
    // Un composant a déjà pris la touche : éditeur, menu, champ de recherche.
    if (event.defaultPrevented) return
    // Une touche Entrée gardée enfoncée n'appuie qu'une fois sur un bouton.
    if (event.repeat && event.key === 'Enter' && (event.target as Element).closest('button')) return event.preventDefault()
    const found = recognize(event)
    if (!found) return
    const { shortcut, tab } = found
    // Une question ouverte : ni raccourci derrière elle, ni ceux du navigateur.
    if (document.querySelector('dialog[open]')) {
      if (shortcut !== 'cancel' && event.ctrlKey) event.preventDefault()
      // Le zoom vaut pour toute la fenêtre : qui ne lit pas le dialogue doit pouvoir l'agrandir.
      if (shortcut.startsWith('zoom')) void ACTIONS[shortcut as 'zoomIn']()
      return
    }
    if (shortcut === 'cancel') {
      if (popups.tip) popups.tip = null
      else if (isFinding) isFinding = false
      // Dans un éditeur, Échap libère Tab : le geste qui en fait sortir ne doit pas annuler un envoi.
      else if (!isEditor(event.target as Element)) void cancelSend(ws)
      return
    }
    if (shortcut === 'filter') {
      // Une touche seule gêne la commande vocale et les frappes involontaires : dans l'arbre seulement (WCAG 2.1.4).
      if (zoneOf(document.activeElement) !== 'tree' || isText(document.activeElement)) return
      event.preventDefault()
      return document.querySelector<HTMLInputElement>('#filter')?.select()
    }
    // La barre de recherche ouverte avance elle-même.
    if ((shortcut === 'findNext' || shortcut === 'findPrevious') && isFinding) return
    event.preventDefault()
    if (event.repeat && !shortcut.startsWith('zoom')) return
    if (shortcut !== 'tab') return void ACTIONS[shortcut]()
    const target = tabs.list[tab! - 1]
    if (target) void ws.activate(target.doc)
  }

  const logError = (reason: unknown) => {
    // Sans conséquence : le navigateur reporte la mesure à l'image suivante.
    if (String(reason).startsWith('ResizeObserver loop')) return
    void api.errorLog({ message: failureText(failureOf(reason)) }).catch(() => {})
  }
</script>

<svelte:window bind:innerWidth={windowWidth} {onkeydown} onerror={(event: Event) => logError((event as ErrorEvent).message)} onunhandledrejection={(event) => logError(event.reason)} oncopycapture={(event) => onCopy(ws, event)} oncutcapture={(event) => onCopy(ws, event)} onfocusin={(event) => {
  zone = zoneOf(event.target as Element)
  isEditing = isEditor(event.target as Element)
}} oncontextmenu={(event) => !isText(event.target as Element) && event.preventDefault()} />

<div class="sr" aria-live="polite">{dialogs.announcement.text}</div>
{#if ws.phase === 'failed'}
  <main class="failed">
    <h1>{t('ui.start.failed')}</h1>
    <p>{t('ui.start.failed_text')}</p>
    <p class="mono">{failureText(failureOf(ws.startFailure))}</p>
  </main>
{:else if ws.phase === 'ready'}
  <div class={['app', { first: isFirst, bottom: !isRight }]} style:--tree="{treeWidth}px" style:--share="{layout.share}%">
    <div class="banners">
      {#if ws.environment?.protected}
        <div class="protected">
          <span class="plate"><Icon name={ws.look.icon} />{ws.environmentName}</span><span class="stripes"></span>
          <span>{t('ui.environment.protected_text')}</span>
          <span class="push"><Button onclick={() => selectEnvironment(ws, ws.previousEnvironment.get(ws.collection!.id) ?? null)}>{t('ui.environment.leave', { name: previousName })}</Button></span>
        </div>
      {/if}
      {#each ws.collections.filter(({ id, state }) => (state.type === 'copied' || state.type === 'renewed') && !ws.postponed.has(id)) as { id, name, state } (id)}
        <Banner icon="lock">
          {t(`ui.identity.${state.type as 'copied' | 'renewed'}`, { name })}
          {#snippet actions()}
            <Button onclick={() => ws.postponed.add(id)}>{t('ui.identity.later')}</Button>
            <Button variant="strong" onclick={() => ws.gate.ask({ about: 'collection', id, isGesture: false })}>{t('ui.identity.answer')}</Button>
          {/snippet}
        </Banner>
      {/each}
      {#each ws.failures as failure (failure)}
        <Banner icon="alert" tone="bad">{failureText(failure)}{#snippet actions()}<Button variant="icon" icon="close" label={t('ui.action.close')} onclick={() => ws.dismiss(failure)} />{/snippet}</Banner>
      {/each}
    </div>
    <TopBar {isFirst} />
    {#if !isFirst}
      <Sidebar />
      <div class="tree-edge">
        <Splitter
          label={t('ui.tree.width')}
          orientation="vertical"
          value={Math.min(treeWidth, treeMax)}
          sizes={TREE_SIZES}
          min={TREE_WIDTH.min}
          max={treeMax}
          step={16}
          at={(event) => event.clientX}
          onchange={(width) => resize(() => (layout.treeWidth = width))}
          onreset={() => resize(() => (layout.treeWidth = null))}
        />
      </div>
    {/if}
    <main tabindex="-1">
      <svelte:boundary onerror={logError}>
      {#if doc}
        <div class="panel" id="panel" role="tabpanel" aria-labelledby="tab-{doc.id}">
          {#if isForm && doc.kind === 'request'}<RequestLine {doc} />{:else if isForm}{#key doc.id}<DocumentHead {doc} />{/key}{/if}
          <ConflictBanner {doc} bind:isComparing />
          {#if isForm}<IssuesBanner {doc} />{/if}
          {#if ws.leftOut.has(doc.id)}
            <Banner icon="alert">
              {t('ui.curl.left_out')} {ws.leftOut.get(doc.id)!.join(' ')} {t('ui.curl.not_sent')}
              {#snippet actions()}<Button variant="icon" icon="close" label={t('ui.action.close')} onclick={() => ws.leftOut.delete(doc.id)} />{/snippet}
            </Banner>
          {/if}
          {#if isComparing && doc.state === 'conflict'}
            <ConflictView {doc} />
          {:else if isForm && doc.kind === 'environment'}
            {#key doc.id}<EnvironmentEditor {doc} />{/key}
          {:else if isForm}
            <!-- Un dossier et la collection n'ont de volet à côté que pour le bilan d'une série. -->
            {const hasAnswer = $derived(doc.kind === 'request' || ws.requestTab === 'run')}
            <div class={['panes', { alone: !hasAnswer }]} bind:this={panes} bind:clientWidth={panesWidth} bind:clientHeight={panesHeight}>
              <RequestPane {doc} onposition={(line, column) => (position = { line, column })} />
              {#if hasAnswer}
                <Splitter
                  label={t('ui.response.size')}
                  orientation={isRight ? 'vertical' : 'horizontal'}
                  value={Math.min(100 - shareMin, Math.max(shareMin, layout.share))}
                  min={shareMin}
                  max={100 - shareMin}
                  step={3}
                  sizes={SHARES}
                  at={shareAt}
                  onchange={(share) => resize(() => (layout.share = share))}
                  onreset={() => resize(() => (layout.share = 50))}
                />
                {#if doc.kind === 'request'}<ResponsePane {doc} bind:isFinding />{:else}<SeriesPane {doc} bind:isFinding />{/if}
              {/if}
            </div>
          {:else}
            {#key doc.id}<TextView {doc} onposition={(line, column) => (position = { line, column })} />{/key}
          {/if}
        </div>
      {:else if ws.waiting?.state.type === 'unreachable'}
        <UnreachablePane collection={ws.waiting} />
      {:else if !tabs.active}
        {#key isFirst}<Home {isFirst} />{/key}
      {/if}
      {#snippet failed(_, reset)}<BrokenPane {reset} />{/snippet}
      </svelte:boundary>
    </main>
    <StatusBar {zone} {isFirst} {isEditing} {position} />
  </div>
  {#if popups.menu}{#key popups.menu}<Menu menu={popups.menu} />{/key}{/if}
  {#if ws.completer.shown}<Completion completion={ws.completer.shown} />{/if}
  {#if popups.tip && !ws.completer.shown}{#key popups.tip}<Tip tip={popups.tip} />{/key}{/if}
  {#if ws.savingAs}<SaveDialog doc={ws.savingAs} />{/if}
  {#if ws.isSearching}<SearchPalette />{/if}
  {#if ws.sheet?.kind === 'settings'}<SettingsDialog section={ws.sheet.section} field={ws.sheet.field} />{:else if ws.sheet?.kind === 'cookies'}<CookiesDialog jar={ws.sheet.jar} site={ws.sheet.site} />{:else if ws.sheet}<ImportReport importing={ws.sheet.importing} />{/if}
  {#if ws.naming?.kind === 'edit'}<EditVariable asked={ws.naming} />{:else if ws.naming}<ExtractVariable doc={ws.naming.doc} selected={ws.naming.selected} />{/if}
  <!-- Après les autres : une question ou le coffre peuvent se poser au-dessus d'un dialogue ouvert. -->
  {#if dialogs.question}{#key dialogs.question}<Question question={dialogs.question} />{/key}{/if}
  {#if ws.gate.asked.collection}<CopyQuestion id={ws.gate.asked.collection.id} />{/if}
  {#if ws.gate.asked.vault}<VaultPrompt isGesture={ws.gate.asked.vault.isGesture} />{/if}
{/if}

<style>
  /* 681 px : deux volets de 340 px et leur séparateur. */
  .app { --main: 681px; --column: clamp(180px, var(--tree), 100% - var(--main)); height: 100%; display: grid; grid-template: auto 38px minmax(0, 1fr) 26px / var(--column) 0 minmax(0, 1fr) }
  .banners { grid-area: 1 / 1 / 2 / 4; min-width: 0 }
  .protected { display: flex; align-items: center; gap: var(--s3); height: 28px; padding: 0 var(--s3) 0 0; background: var(--env-tint); color: var(--text); border-bottom: 1px solid var(--env-line); white-space: nowrap; overflow: hidden }
  .plate { display: flex; align-items: center; gap: 6px; align-self: stretch; padding: 0 var(--s4); background: var(--env); color: var(--env-ink); font-weight: 700; letter-spacing: .06em; text-transform: uppercase }
  .stripes { align-self: stretch; width: 72px; flex: none; margin-left: calc(-1 * var(--s3)); background: repeating-linear-gradient(-45deg, var(--env) 0 8px, transparent 8px 16px) }
  .protected :global(button) { height: 22px; border-color: var(--env-line) }
  .tree-edge { grid-area: 3 / 2 / 4 / 3; width: 1px; display: grid }
  main { grid-area: 3 / 3 / 4 / 4; min-width: 0; min-height: 0 }
  main:focus-visible { outline: none }
  .first main { grid-column: 1 / 4 }
  .panel { height: 100%; display: flex; flex-direction: column; overflow: hidden auto }
  .panel > :global(*) { flex-shrink: 0 }
  .panes { --min: min(340px, 50% - 1px); flex: 1 0 0; min-height: 321px; display: grid; grid-template: minmax(0, 1fr) / minmax(var(--min), var(--share)) 1px minmax(var(--min), 1fr) }
  .bottom .panes { --min: min(160px, 50% - 1px); grid-template: minmax(var(--min), var(--share)) 1px minmax(var(--min), 1fr) / minmax(0, 1fr) }
  .panes.alone, .bottom .panes.alone { min-height: 240px; grid-template: minmax(0, 1fr) / minmax(0, 1fr) }
  /* Zoom fort ou petite fenêtre : la réponse passe dessous, les bandeaux se replient, l'ensemble défile. */
  @media (max-width: 760px) {
    .app { --main: 341px }
    .protected { flex-wrap: wrap; height: auto; min-height: 28px; padding-bottom: 3px; white-space: normal }
    .plate { min-height: 28px }
    .protected > :global(span:nth-child(3)) { flex: 1 1 200px }
  }
  @media (max-height: 480px) { .bottom .panes { min-height: 440px } }
  .failed { padding: 48px; display: grid; gap: var(--s4); align-content: start; height: 100%; background: var(--bg2) }
  .failed p { color: var(--text2) }
</style>
