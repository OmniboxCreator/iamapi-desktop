<script lang="ts">
  import { t } from '../lib/i18n.svelte'
  import { useWorkspace } from '../lib/state/context'
  import type { OpenDocument } from '../lib/state/documents.svelte'

  let { doc }: { doc: OpenDocument } = $props()
  const ws = useWorkspace()
  const collection = $derived(ws.collectionOf(doc))
</script>

<div>
  {#if collection}
    {const id = $derived(collection.id)}
    <label>
      <input type="checkbox" checked={ws.scripted.has(id)} aria-describedby="scripts-warning"
        onchange={event => event.currentTarget.checked ? ws.allowScripts(id) : ws.revokeScripts(id)} />
      {t('ui.scripts.trust', { name: collection.name })}
    </label>
    {#if ws.scripted.has(id)}
      <label>
        <input type="checkbox" checked={ws.scriptModules.has(id)}
          onchange={event => ws.allowScripts(id, event.currentTarget.checked)} />
        {t('ui.scripts.modules')}
      </label>
    {/if}
    <p id="scripts-warning">{t('ui.scripts.warning')}</p>
  {:else}
    <p>{t('ui.scripts.draft')}</p>
  {/if}
</div>

<style>
  div { padding: 6px 12px; overflow-wrap: anywhere }
  label { display: flex; align-items: center; gap: var(--s2) }
  p { color: var(--text2); font-size: var(--t2) }
</style>
