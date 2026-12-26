<script lang="ts">
  import Button from '../components/Button.svelte'
  import type { Exchange, Header } from '../lib/api'
  import { t } from '../lib/i18n.svelte'
  import { keepScroll } from '../lib/scroll'
  import { copy } from '../lib/state/actions'
  import { useWorkspace } from '../lib/state/context'
  import type { OpenDocument } from '../lib/state/documents.svelte'
  import { Revealed } from '../lib/state/revealed.svelte'

  let { doc, exchange }: { doc: OpenDocument; exchange: Exchange } = $props()
  const ws = useWorkspace()
  const revealed = new Revealed<Array<Header>>()
  const headers = $derived(revealed.value ?? exchange.headers)
  const hasMasked = $derived(exchange.headers.some((header) => header.masked))

  const toggle = () => revealed.toggle(() => ws.attempt(ws.api.responseRevealHeaders({ response: exchange.response })))
  $effect(() => revealed.hide)
  const copyAll = () => copy(ws, headers.map((header) => `${header.name}: ${header.value}`).join('\n'), t('ui.headers.copied'), revealed.value !== null)
</script>

<svelte:window onblur={revealed.hide} />

<div class="scroll" id="response-panel" role="tabpanel" aria-labelledby="response-headers" {@attach keepScroll(ws, `${doc.id} ${exchange.response} headers`)}>
  <table class="reading">
    <thead><tr><th>{t('ui.table.name')}</th><th>{t('ui.table.value')}</th></tr></thead>
    <tbody>
      {#each headers as header, i (i)}<tr><td class="mono">{header.name}</td><td class="mono">{header.value}</td></tr>{/each}
    </tbody>
  </table>
  <p>
    <Button icon="copy" onclick={copyAll}>{t('ui.headers.copy')}</Button>
    {#if hasMasked}<Button icon="eye" aria-pressed={revealed.value !== null} onclick={toggle}>{revealed.value ? t('ui.secret.hide') : t('ui.headers.reveal')}</Button>{/if}
  </p>
</div>

<style>
  p { display: flex; gap: var(--s3); padding: var(--s4) 14px }
</style>
