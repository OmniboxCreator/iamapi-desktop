<script lang="ts">
  import Button from '../components/Button.svelte'
  import Issues from '../components/Issues.svelte'
  import KeyValueTable from '../components/KeyValueTable.svelte'
  import type { Param, RequestFile } from '../lib/api'
  import { descriptionOf } from '../lib/entries'
  import { plural, t } from '../lib/i18n.svelte'
  import { issuesAt } from '../lib/places'
  import { keepScroll } from '../lib/scroll'
  import { useWorkspace } from '../lib/state/context'
  import type { OpenDocument } from '../lib/state/documents.svelte'
  import { requestFile } from '../lib/state/workspace.svelte'
  import { paramsOf, withParams, writeParams } from '../lib/url'

  let { doc }: { doc: OpenDocument } = $props()
  const ws = useWorkspace()
  const http = $derived(requestFile(doc).http)
  const params = $derived(paramsOf(String(http?.url ?? ''), http?.params ?? []))
  let table: ReturnType<typeof KeyValueTable> | undefined = $state()
  let wantsDescriptions = $state<boolean | null>(null)
  const showDescriptions = $derived(wantsDescriptions ?? params.some((param) => descriptionOf(param) !== ''))

  /** L'adresse fait foi : elle est réécrite d'après les lignes actives. */
  const change = (next: Array<Param>) =>
    ws.documents.editValue<RequestFile>(doc, (file) => ({ ...file, http: withParams(file.http ?? {}, writeParams(String(file.http?.url ?? ''), next), next) }))
</script>

<div class="tools">
  <span>{params.length ? plural('ui.count.params', params.length) : ''}</span>
  <span class="push"></span>
  {#if params.length}<Button variant="icon" icon="note" label={t('ui.table.describe')} aria-pressed={showDescriptions} onclick={() => (wantsDescriptions = !showDescriptions)} />{/if}
  <Button variant="quiet" icon="plus" data-add onclick={() => table?.add()}>{t('ui.params.add')}</Button>
</div>
<div class="scroll" {@attach keepScroll(ws, `${doc.id} params`)}>
  <!-- L'adresse refait la liste : le rang d'une ligne n'est pas celui du fichier, ses problèmes se disent à part. -->
  <div class="issues"><Issues issues={issuesAt(doc.issues, '/http/params')} place="/http/params" /></div>
  <!-- Toujours monté : « Ajouter » passe par lui. -->
  <div class={{ sr: !params.length }} inert={!params.length}>
    <KeyValueTable bind:this={table} {doc} label={t('ui.request.params')} rows={params} field="" isFixed={(param) => param.type === 'path'} {showDescriptions} onchange={change} />
  </div>
  {#if !params.length}
    <div class="empty"><h2>{t('ui.params.none')}</h2><p>{t('ui.params.none_text')}</p></div>
  {/if}
</div>
