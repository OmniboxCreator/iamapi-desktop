<script lang="ts">
  import Button from '../components/Button.svelte'
  import CodeEditor from '../components/CodeEditor.svelte'
  import Icon from '../components/Icon.svelte'
  import Issues from '../components/Issues.svelte'
  import KeyValueTable from '../components/KeyValueTable.svelte'
  import type { Body, Entry, Failure, FileEntry, MultipartField, RequestFile } from '../lib/api'
  import { failureOf } from '../lib/api/failure'
  import { bodyOf, bodyPlace, currentBody, isTextBody, remember, withBody, withContentType, type Written } from '../lib/body'
  import { descriptionOf } from '../lib/entries'
  import { faultOf } from '../lib/fault'
  import { failureText, hasText, type Key, size, t } from '../lib/i18n.svelte'
  import { fileFailure, issuesAt } from '../lib/places'
  import { useWorkspace } from '../lib/state/context'
  import type { OpenDocument } from '../lib/state/documents.svelte'
  import { methodOf, requestFile } from '../lib/state/workspace.svelte'
  import FileTrouble from '../components/FileTrouble.svelte'
  import FileBody from './FileBody.svelte'
  import FormBody, { formWidth } from './FormBody.svelte'

  let { doc, onposition }: { doc: OpenDocument; onposition: (line: number, column: number) => void } = $props()
  const ws = useWorkspace()
  const context = $derived(ws.contexts.of(doc.id))
  const body = $derived(currentBody(requestFile(doc)))
  const text = $derived(isTextBody(body) ? String(body.data ?? '') : '')
  /** Ce que le cœur sait contrôler et mettre en forme. Vide : ni l'un, ni l'autre. */
  const syntax = $derived(['json', 'xml'].includes(body.type) ? body.type.toUpperCase() : '')
  const failure = $derived(syntax ? (context.preview?.bodyFailure ?? null) : null)
  const fault = $derived(faultOf(failure))
  let editor: ReturnType<typeof CodeEditor> | undefined = $state()
  let table: ReturnType<typeof KeyValueTable> | ReturnType<typeof FormBody> | undefined = $state()
  let files: ReturnType<typeof FileBody> | undefined = $state()
  const parts = $derived(body.type === 'multipart-form' ? ((body.data ?? []) as Array<MultipartField>) : [])
  let wantsTypes = $state<boolean | null>(null)
  let width = $state(0)
  let wantsDescriptions = $state<boolean | null>(null)
  const showDescriptions = $derived(wantsDescriptions ?? parts.some((part) => descriptionOf(part as Entry) !== ''))
  /** D'elle-même, cette colonne ne s'ouvre que si tout tient : sinon, elle pousserait hors du volet la croix de chaque ligne. */
  const showTypes = $derived(wantsTypes ?? (width >= formWidth(true, showDescriptions) && parts.some((part) => Boolean(part.contentType))))

  const KINDS: Array<[Body['type'], Key]> = [
    ['none', 'ui.body.none'],
    ['json', 'ui.body.json'],
    ['xml', 'ui.body.xml'],
    ['text', 'ui.body.text'],
    ['form-urlencoded', 'ui.body.form'],
    ['multipart-form', 'ui.body.multipart'],
    ['file', 'ui.body.binary'],
  ]
  const kindLabel = $derived.by(() => {
    const known = KINDS.find(([type]) => type === body.type)
    return known ? t(known[1]) : body.type
  })

  const change = (next: Body) => ws.documents.editValue<RequestFile>(doc, (file) => withBody(file, next))

  const kept = () => (ws.kept.get(`${doc.id} bodies`) ?? {}) as Written

  function chooseKind(id: string) {
    const type = id as Body['type']
    if (type === body.type) return
    const written = remember(kept(), body)
    ws.kept.set(`${doc.id} bodies`, written)
    ws.documents.editValue<RequestFile>(doc, (old) => {
      const file = withBody(old, bodyOf(type, written))
      return { ...file, http: { ...file.http, headers: withContentType(file.http?.headers ?? [], type) } }
    })
  }

  function showKinds(event: MouseEvent) {
    // Un type que ce menu ne sait pas créer, SPARQL par exemple, se retrouve aussi après un détour.
    const known = KINDS.map(([id, key]) => ({ id: id as string, label: t(key) }))
    const own = [body.type, ...Object.keys(kept().others ?? {})].find((type) => !known.some(({ id }) => id === type))
    ws.popups.open({
      anchor: event.currentTarget as HTMLElement,
      label: t('ui.body.kind'),
      items: [...known, ...(own ? [{ id: own, label: own }] : [])].map((item) => ({ ...item, checked: item.id === body.type })),
      pick: chooseKind,
    })
  }

  /** Taille des fichiers joints au dernier contrôle, si elle a changé pendant que l'on était dans une autre application. */
  let sizes = $state.raw<{ before: number; now: number; revision: number } | null>(null)
  const isJoining = $derived(parts.some((part) => part.type === 'file') || body.type === 'file')
  const resized = $derived(sizes?.revision === doc.revision ? sizes : null)
  async function recheck() {
    if (!isJoining) return
    const before = context.preview?.bodySize
    await ws.contexts.refresh(doc)
    const now = context.preview?.bodySize
    if (before !== undefined && now !== undefined && before !== now) sizes = { before, now, revision: doc.revision }
  }

  /** Ce qui manque ou gêne, « virgule attendue » ; vide si le cœur ne le dit pas. */
  function because({ params }: Failure): string {
    const key = `ui.json.${params.expected}`
    return hasText(key) ? t('ui.body.because', { reason: t(key) }) : ''
  }
  /** « JSON invalide, ligne 3 ». Un corps trop imbriqué n'a pas de ligne fautive : son propre texte suffit. */
  const invalid = (refusal: Failure) => (refusal.code === 'convert.syntax' ? t('ui.body.invalid', { syntax, line: refusal.params.line ?? '?' }) : failureText(refusal))
  const faultText = $derived(failure && invalid(failure) + because(failure))
  // Une fois la frappe posée : l'annoncer à chaque lettre couvrirait ce que l'on tape.
  $effect(() => {
    const said = faultText
    if (!said) return
    const timer = setTimeout(() => ws.dialogs.announce(said), 1000)
    return () => clearTimeout(timer)
  })

  async function format() {
    const asked = body
    if (asked.type !== 'json' && asked.type !== 'xml') return
    try {
      const formatted = await ws.api.bodyFormat({ text, kind: asked.type })
      // Relu dans le document : ce volet a pu quitter l'écran.
      const now = currentBody(requestFile(doc))
      if (now.type !== asked.type || now.data !== asked.data) ws.say('ui.body.changed')
      else if (formatted === String(asked.data ?? '')) ws.say('ui.body.already_formatted')
      else change({ ...asked, data: formatted })
    } catch (reason) {
      const refusal = failureOf(reason)
      const place = faultOf(refusal)
      if (!place) return ws.dialogs.fail(failureText(refusal))
      editor?.goTo(place)
      ws.dialogs.say(invalid(refusal) + because(refusal))
    }
  }
</script>

<svelte:window onfocus={recheck} />

<div class="tools">
  <span class="kind"><Button variant="quiet" aria-haspopup="menu" aria-label="{t('ui.body.kind')} {kindLabel}" onclick={showKinds}>{kindLabel}<Icon name="down" /></Button></span>
  {#if syntax}
    <Button variant="quiet" onclick={format}>{t('ui.body.format')}</Button>
    {#if failure}
      <button type="button" class="state bad" id="body-fault" title={t('ui.body.go_to_fault')} onclick={() => fault && editor?.goTo(fault)}>
        <Icon name="alert" /><span class="names">{invalid(failure)}<span class="reason">{because(failure)}</span></span>
      </button>
    {:else if context.preview && text.trim()}
      <span class="state good"><Icon name="check" /><span class="names">{t('ui.body.valid', { syntax })}</span></span>
    {/if}
  {:else if body.type === 'form-urlencoded'}
    <span class="push"><Button variant="quiet" icon="plus" data-add onclick={() => table?.add()}>{t('ui.body.add_field')}</Button></span>
  {:else if body.type === 'multipart-form' || body.type === 'file'}
    {#if resized}
      {const text = $derived(t('ui.files.changed', { before: size(resized.before), now: size(resized.now) }))}
      <span class="state start warn" data-tip={text}><Icon name="alert" /><span class="names">{text}</span></span>
    {:else if context.preview?.bodySize && (parts.length || body.type === 'file')}
      <span class="weight">{size(context.preview.bodySize)}</span>
    {/if}
    <span class="push"></span>
    {#if body.type === 'file'}
      <Button variant="quiet" icon="plus" label={t('ui.files.add')} data-add onclick={() => files?.pickMore()}><span class="long">{t('ui.files.add')}</span></Button>
    {:else}
      {#if parts.length}
        <Button variant="icon" icon="tag" label={t('ui.body.content_types')} aria-pressed={showTypes} onclick={() => (wantsTypes = !showTypes)} />
        <Button variant="icon" icon="note" label={t('ui.table.describe')} aria-pressed={showDescriptions} onclick={() => (wantsDescriptions = !showDescriptions)} />
      {/if}
      <Button variant="quiet" icon="plus" label={t('ui.body.add_field')} data-add onclick={() => table?.add()}><span class="long">{t('ui.body.add_field')}</span></Button>
    {/if}
  {/if}
</div>
<!-- Ces deux types montrent les problèmes à leur ligne. -->
{#if !['multipart-form', 'file'].includes(body.type)}<div class="issues"><Issues issues={issuesAt(doc.issues, '/http/body')} place="/http/body" /></div>{/if}
<!-- Fichier refusé que le cœur n'a pas su rattacher à sa ligne : dit quand même, avec le même geste. -->
{#if isJoining && fileFailure(context.failure, null)}<div class="unplaced"><FileTrouble {doc} field={null} /></div>{/if}
<div class="scroll" bind:clientWidth={width}>
  {#if isTextBody(body)}
    {#key body.type}
      <CodeEditor
        bind:this={editor}
        {text}
        label={t('ui.body.editor', { kind: kindLabel })}
        language={body.type === 'json' ? 'json' : 'text'}
        variables={context.variables}
        memory="{doc.id} body {body.type}"
        {fault}
        faultId="body-fault"
        onchange={(next) => change({ ...body, data: next } as Body)}
        {onposition}
      />
    {/key}
  {:else if body.type === 'form-urlencoded'}
    <KeyValueTable bind:this={table} {doc} label={t('ui.body.form')} rows={(body.data ?? []) as Array<Entry>} field="" showDescriptions={false} onchange={(data) => change({ ...body, data } as Body)} />
  {:else if body.type === 'multipart-form'}
    <FormBody bind:this={table} {doc} rows={parts} field="{bodyPlace(requestFile(doc))}/data" {showTypes} {showDescriptions} onchange={(data) => change({ ...body, data } as Body)} />
  {:else if body.type === 'file'}
    <FileBody bind:this={files} {doc} entries={(body.data ?? []) as Array<FileEntry>} field="{bodyPlace(requestFile(doc))}/data" onchange={(data) => change({ ...body, data } as Body)} />
  {:else if body.type === 'none'}
    <div class="empty">
      <h2>{t('ui.body.nothing')}</h2>
      <p>{['GET', 'DELETE'].includes(methodOf(doc)) ? t('ui.body.not_needed', { method: methodOf(doc) }) : t('ui.body.choose')}</p>
    </div>
  {:else}
    <div class="empty"><h2>{kindLabel}</h2><p>{t('ui.body.read_only')}</p></div>
  {/if}
</div>

<style>
  .kind { margin-left: -4px !important }
  .unplaced { flex: none; padding-top: 6px; border-bottom: 1px solid var(--rule) }
  .kind :global(button) { color: var(--text); height: 24px; padding: 0 4px 0 8px }
  .state { display: flex; align-items: center; gap: 4px; min-width: 0; margin-left: auto; font-size: var(--t2); white-space: nowrap }
  .start { margin-left: var(--s3) }
  .weight { margin-left: var(--s3); font: var(--t2)/1 var(--mono); white-space: nowrap }
  .kind :global(svg) { margin-right: -4px }
  .names { overflow: hidden; text-overflow: ellipsis }
  button.state { height: 24px; padding: 0 4px; text-decoration: underline; text-underline-offset: 3px }
  .scroll { overflow: hidden auto }
  @container (max-width: 520px) { .reason { display: none } }
  @container (max-width: 470px) { .long { display: none } }
</style>
