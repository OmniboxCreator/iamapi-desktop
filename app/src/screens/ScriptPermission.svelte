<script lang="ts">
  import { t } from '../lib/i18n.svelte'
  import { useWorkspace } from '../lib/state/context'
  import type { OpenDocument } from '../lib/state/documents.svelte'

  let { doc }: { doc: OpenDocument } = $props()
  const ws = useWorkspace()
  const collection = $derived(ws.collectionOf(doc))

  /** Le système pose la question ; refusée, la case revient à ce que dit Rust. */
  async function change(box: HTMLInputElement, modules: boolean) {
    const { id } = collection!
    const isAsked = box.checked
    box.checked = !isAsked
    await ws.attempt<unknown>(isAsked ? ws.api.scriptsAllow({ collection: id, modules }) : ws.api.scriptsForget({ collection: id, modules }))
  }
</script>

<div>
  {#if collection}
    <label>
      <input type="checkbox" checked={collection.scripts !== 'off'} aria-describedby="scripts-warning"
        onchange={event => change(event.currentTarget, false)} />
      {t('ui.scripts.trust', { name: collection.name })}
    </label>
    {#if collection.scripts !== 'off'}
      <label>
        <input type="checkbox" checked={collection.scripts === 'modules'}
          onchange={event => change(event.currentTarget, true)} />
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
