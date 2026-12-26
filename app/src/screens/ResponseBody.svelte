<script lang="ts">
  import { type Snippet, tick, untrack } from 'svelte'
  import Banner from '../components/Banner.svelte'
  import Button from '../components/Button.svelte'
  import RowsView from '../components/RowsView.svelte'
  import SearchBar from '../components/SearchBar.svelte'
  import type { Exchange, Failure, Match, ResponseFormat, ResponseView } from '../lib/api'
  import { failureOf } from '../lib/api/failure'
  import { failureText, size, t } from '../lib/i18n.svelte'
  import { gutterWidth } from '../lib/rows'
  import { useWorkspace } from '../lib/state/context'
  import type { OpenDocument } from '../lib/state/documents.svelte'

  type Props = { doc: OpenDocument; exchange: Exchange; isActive: boolean; isFinding: boolean; tabs: Snippet }
  let { doc, exchange, isActive, isFinding = $bindable(), tabs }: Props = $props()
  const ws = useWorkspace()
  const { api, layout } = ws

  /** Au-delà, rien n'est affiché d'office. */
  const HEAVY = 10 * 1024 ** 2
  const isText = $derived(['json', 'xml', 'html', 'text'].includes(exchange.body))
  const isHeavy = $derived(exchange.size > HEAVY)
  const hasPreview = $derived(exchange.body === 'html' || (exchange.body === 'xml' && exchange.contentType?.startsWith('image/svg+xml')))
  const memory = $derived(`${doc.id} ${exchange.response}`)
  let isWanted = $state(untrack(() => ws.kept.has(`${memory} wanted`)))
  let view = $state.raw<ResponseView | null>(null)
  let failure = $state.raw<Failure | null>(null)
  let match = $state.raw<{ view: string; match: Match } | null>(null)
  let panel: HTMLElement | undefined = $state()
  let ruler: HTMLElement | undefined = $state()

  const hasNumbers = (format: ResponseFormat) => exchange.body !== 'json' || format === 'pretty'
  /** Caractères qui tiennent dans le volet. shortcut: mesuré à la demande ; élargir ensuite le volet garde les rangées. */
  function columns(format: ResponseFormat): number {
    const width = ruler ? ruler.getBoundingClientRect().width / 100 : 0
    // Retraits du texte et ascenseur. Le nombre de rangées n'est pas encore connu : la taille du corps le dépasse.
    const margins = 44 + (hasNumbers(format) ? gutterWidth(exchange.size, width) : 0)
    return width && panel ? Math.min(400, Math.max(40, Math.floor((panel.clientWidth - margins) / width))) : 120
  }

  /** Une vue garde ses plis tant que Rust garde la réponse : revenir dessus ne la reconstruit pas. */
  async function load(format: ResponseFormat) {
    failure = null
    const key = `${memory} ${format}`
    const kept = ws.kept.get(key) as ResponseView | undefined
    if (kept) return void (view = kept)
    try {
      const next = await api.responseView({ response: exchange.response, format, reveal: false, columns: columns(format) })
      ws.kept.set(key, next)
      if (layout.format === format) view = next
    } catch (reason) {
      const refusal = failureOf(reason)
      // Interrompue par une autre forme, demandée depuis : c'est elle qui s'affichera, ou celle-ci redemandée.
      if (layout.format === format && refusal.code !== 'ui.cancelled') failure = refusal
    }
  }
  $effect(() => {
    if (!isActive || !isText || (isHeavy && !isWanted)) return
    const { format } = layout
    untrack(() => void load(format))
  })
  /** Effacée pour faire de la place aux autres réponses : la refaire. Si le corps est parti aussi, le volet le dit. */
  function renew() {
    ws.kept.delete(`${memory} ${layout.format}`)
    void load(layout.format)
  }
  function showHeavy() {
    ws.kept.set(`${memory} wanted`, true)
    isWanted = true
  }

  async function closeSearch() {
    isFinding = false
    await tick()
    panel?.querySelector<HTMLElement>('.cm-content')?.focus()
  }

  function toggleFormat() {
    layout.format = layout.format === 'pretty' ? 'raw' : 'pretty'
    layout.changed()
  }
  const copy = () => view && ws.attempt(api.responseCopy({ view: view.id, range: null }).then(() => ws.say('ui.response.copied')))
  const save = async () => {
    if (await ws.attempt(api.responseSave({ response: exchange.response }))) ws.say('ui.response.saved')
  }
  const preview = () => ws.attempt(api.responseOpenHtml({ response: exchange.response }))
  const ACTIONS: Record<string, () => unknown> = { preview, format: toggleFormat, find: () => (isFinding = true), copy, save }
  function showActions(event: MouseEvent) {
    ws.popups.open({
      anchor: event.currentTarget as HTMLElement,
      label: t('ui.response.actions'),
      items: [
        ...(hasPreview ? [{ id: 'preview', label: t('ui.response.preview') }] : []),
        { id: 'format', label: layout.format === 'pretty' ? t('ui.response.raw') : t('ui.response.pretty') },
        { id: 'find', label: t('ui.response.find'), keys: ['Control', 'F'] },
        { id: 'copy', label: t('ui.response.copy') },
        { id: 'save', label: t('ui.response.save') },
      ],
      pick: (id) => ACTIONS[id]?.(),
    })
  }
  /** Pourquoi la vue n'est pas mise en forme. Trop imbriquée, elle n'a pas de ligne fautive. */
  const reasonOf = (refusal: Failure) => (refusal.code === 'convert.syntax' ? t('ui.body.invalid', { syntax: exchange.body.toUpperCase(), line: refusal.params.line ?? '?' }) : failureText(refusal))
  const formatLabel = $derived(layout.format === 'pretty' ? t('ui.response.raw') : t('ui.response.pretty'))
</script>

<div class="tools">
  {@render tabs()}
  {#if isActive && view}
    <span class="push"></span>
    <span class={['wide', { more: hasPreview }]}>
      {#if hasPreview}<Button variant="quiet" onclick={preview}>{t('ui.response.preview')}</Button>{/if}
      <Button variant="quiet" onclick={toggleFormat}>{formatLabel}</Button>
      <Button variant="icon" icon="search" label={t('ui.response.find')} shortcut="find" onclick={() => (isFinding = true)} />
      <Button variant="icon" icon="copy" label={t('ui.response.copy')} onclick={copy} />
      <Button variant="icon" icon="download" label={t('ui.response.save')} onclick={save} />
    </span>
    <span class="narrow"><Button variant="icon" icon="more" label={t('ui.response.actions')} aria-haspopup="menu" onclick={showActions} /></span>
  {:else if isActive && (failure || exchange.body === 'image')}
    <span class="push"></span>
    <Button variant="icon" icon="download" label={t('ui.response.save')} onclick={save} />
  {/if}
</div>
{#if isActive}
  <div class="panel" id="response-panel" role="tabpanel" aria-labelledby="response-body" bind:this={panel}>
    <i class="ruler mono" bind:this={ruler}></i>
    {#if failure}
      <div class="empty"><h2>{t('ui.response.unreadable')}</h2><p>{failureText(failure)}</p></div>
    {:else if exchange.body === 'empty'}
      <div class="empty"><h2>{t('ui.response.empty')}</h2>{#if exchange.status === 204}<p>{t('ui.response.empty_text')}</p>{/if}</div>
    {:else if exchange.body === 'image'}
      <div class="scroll image"><img src={api.responseImageUrl(exchange.response)} alt={t('ui.response.image')} /></div>
    {:else if !isText || (isHeavy && !isWanted)}
      <div class="empty">
        <h2>{t('ui.response.file', { type: exchange.contentType ?? t('ui.response.unknown_type'), size: size(exchange.size) })}</h2>
        {#if isText}<p>{t('ui.response.heavy')}</p>{/if}
        <p class="buttons">
          {#if isText}<Button onclick={showHeavy}>{t('ui.response.show')}</Button>{/if}
          <Button icon="download" onclick={save}>{t('ui.response.save')}</Button>
        </p>
      </div>
    {:else if view}
      {#if isFinding}<SearchBar {view} bind:match onclose={closeSearch} />{/if}
      {#if view.failure}<Banner icon="alert">{t('ui.response.not_pretty', { reason: reasonOf(view.failure) })}</Banner>{/if}
      <div class="rows">
        {#key view.id}
          <RowsView {view} isColored={exchange.body === 'json' && view.format === 'pretty'} hasNumbers={hasNumbers(view.format)} match={match?.view === view.id ? match.match : null} memory="{memory} {view.id} place" onlost={renew} />
        {/key}
      </div>
    {/if}
  </div>
{/if}

<style>
  .tools { padding-left: 4px }
  /* Largeur de 100 caractères, pour couper les longues lignes. */
  .ruler { position: absolute; width: 100ch; height: 0; visibility: hidden; font-size: var(--t3) }
  .panel { flex: 1; min-height: 0; display: flex; flex-direction: column }
  .rows { flex: 1; min-height: 0; position: relative }
  .wide, .narrow { display: flex; flex: none }
  .narrow { display: none }
  .buttons { display: flex; gap: var(--s3) }
  .image { display: grid; place-items: center; padding: var(--s5) }
  img { max-width: 100% }
  @container (max-width: 420px) { .wide { display: none } .narrow { display: flex } }
  @container (max-width: 460px) { .more { display: none } .more + .narrow { display: flex } }
</style>
