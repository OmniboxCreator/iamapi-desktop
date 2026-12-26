<script lang="ts">
  import Button from '../components/Button.svelte'
  import KeyValueTable from '../components/KeyValueTable.svelte'
  import type { Entry } from '../lib/api'
  import { descriptionOf } from '../lib/entries'
  import { t } from '../lib/i18n.svelte'
  import { placeOf, readAt, writeAt } from '../lib/places'
  import { keepScroll } from '../lib/scroll'
  import { useWorkspace } from '../lib/state/context'
  import type { OpenDocument } from '../lib/state/documents.svelte'

  let { doc }: { doc: OpenDocument } = $props()
  const ws = useWorkspace()
  const field = $derived(placeOf(doc.kind, 'headers'))
  const written = () => (doc.misshapen ? [] : ((readAt(doc.value, field) ?? []) as Array<Entry>))
  const headers = $derived(written())
  const sent = $derived(headers.filter((header) => header.disabled !== true).length)
  /** Hérités ou ajoutés à l'envoi : tout ce que la requête n'écrit pas elle-même. */
  const added = $derived(ws.contexts.of(doc.id).preview?.headers.filter((header) => header.origin?.level !== 'request') ?? [])
  let table: ReturnType<typeof KeyValueTable> | undefined = $state()
  let wantsDescriptions = $state<boolean | null>(null)
  const showDescriptions = $derived(wantsDescriptions ?? headers.some((header) => descriptionOf(header) !== ''))

  /** Même liste que Rust, qui refuse d'enregistrer une valeur en clair dans ces en-têtes. */
  const SENSITIVE = ['authorization', 'proxy-authorization', 'cookie']
  const isSensitive = (header: Entry) => SENSITIVE.includes(String(header.name ?? '').trim().toLowerCase())
  const change = (next: Array<Entry>) => ws.documents.editValue(doc, (file) => writeAt(file, field, next))
</script>

<div class="tools">
  <span>{headers.length ? t('ui.headers.sent', { sent, total: headers.length }) : ''}</span>
  <span class="push"></span>
  {#if headers.length}<Button variant="icon" icon="note" label={t('ui.table.describe')} aria-pressed={showDescriptions} onclick={() => (wantsDescriptions = !showDescriptions)} />{/if}
  <Button variant="quiet" icon="plus" data-add onclick={() => table?.add()}>{t('ui.headers.add')}</Button>
</div>
<div class="scroll" {@attach keepScroll(ws, `${doc.id} headers`)}>
  <div class={{ sr: !headers.length }} inert={!headers.length}>
    <KeyValueTable bind:this={table} {doc} label={t('ui.request.headers')} rows={headers} {field} {isSensitive} suggest={{ name: 'header-name', value: (header) => `header-value:${header.name ?? ''}` }} latest={written} {showDescriptions} onchange={change} />
  </div>
  {#if !headers.length && doc.kind !== 'request'}
    <div class="empty"><h2>{t('ui.headers.none')}</h2><p>{t('ui.headers.none_text')}</p></div>
  {/if}
  {#if added.length}
    <div class="added">
      <h3>{t('ui.headers.added')}</h3>
      <dl>
        {#each added as header, i (i)}<dt>{header.name}</dt><dd>{header.value}</dd>{/each}
      </dl>
    </div>
  {/if}
</div>

<style>
  .added { padding: var(--s4) 14px; color: var(--text2) }
  h3 { font-size: var(--t3); margin-bottom: 6px }
  dl { display: grid; grid-template-columns: max-content 1fr; gap: 4px var(--s5); font: var(--t2)/1.5 var(--mono) }
  dt { color: var(--key) }
  dd { overflow-wrap: anywhere }
</style>
