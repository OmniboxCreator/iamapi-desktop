<script lang="ts">
  import Button from '../components/Button.svelte'
  import type { Collection } from '../lib/api'
  import { failureText, t } from '../lib/i18n.svelte'
  import { useWorkspace } from '../lib/state/context'

  /** L'onglet attend un dossier qui ne répond pas : disque débranché, partage réseau perdu. */
  let { collection }: { collection: Collection } = $props()
  const ws = useWorkspace()
  const isRetrying = $derived(ws.retrying.has(collection.id))
</script>

<div class="away" id="panel" role="tabpanel" aria-labelledby="tab-{ws.tabs.active}" data-zone="request">
  <div>
    <h2>{t('ui.unreachable.title', { name: collection.name })}</h2>
    {#if collection.state.type === 'unreachable'}<p>{failureText(collection.state.failure)}</p>{/if}
    <p class="path mono">{collection.root}</p>
    <p>{t('ui.unreachable.text')}</p>
  </div>
  <p class="buttons">
    <Button variant="strong" icon="retry" aria-disabled={isRetrying || undefined} onclick={() => ws.retry(collection.id)}>{isRetrying ? t('ui.unreachable.trying') : t('ui.action.try_again')}</Button>
    <Button onclick={() => ws.tabs.active && ws.close(ws.tabs.active)}>{t('ui.tab.close')}</Button>
  </p>
</div>

<style>
  .away { height: 100%; padding: var(--s6) 24px; display: grid; align-content: start; gap: var(--s5); background: var(--bg2); border-top: 1px solid var(--edge) }
  h2 { font-size: var(--t5); line-height: 1.25 }
  p { max-width: 680px; margin-top: 6px; color: var(--text2) }
  .path { color: var(--text); overflow-wrap: anywhere }
  .buttons { display: flex; gap: var(--s3) }
</style>
