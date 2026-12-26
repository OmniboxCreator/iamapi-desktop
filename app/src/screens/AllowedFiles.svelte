<script lang="ts">
  import Button from '../components/Button.svelte'
  import type { Collection } from '../lib/api'
  import { t } from '../lib/i18n.svelte'
  import { useWorkspace } from '../lib/state/context'

  /** Fichiers hors du dossier que ses requêtes peuvent joindre, ou employer comme certificats, acceptés un à un sur ce poste. */
  let { collection, certificate = false }: { collection: Collection; certificate?: boolean } = $props()
  const files = $derived(certificate ? collection.allowedCertificates : collection.allowedFiles)
  const label = $derived(certificate ? 'ui.files.allowed_certificates' : 'ui.files.allowed')
  const ws = useWorkspace()
  let list: HTMLElement | undefined = $state()

  async function forget(rank: number) {
    if ((await ws.attempt(ws.api.filesForget({ collection: collection.id, file: rank, certificate }).then(() => true))) !== null) ws.say('ui.files.forgotten')
    // La ligne part avec son bouton : le focus passe à la voisine, sinon au volet.
    list?.querySelector<HTMLElement>(`li:nth-child(${Math.max(1, rank)}) button`)?.focus()
  }
</script>

{#if files.length}
  <ul bind:this={list} aria-label={t(label)}>
    {#each files as file, i (file)}
      <li><span class="mono">{file}</span><Button variant="icon" icon="close" label={t('ui.files.forget', { path: file })} onclick={() => forget(i)} /></li>
    {/each}
  </ul>
{:else}
  <p class="none">{t('ui.files.none_allowed')}</p>
{/if}

<style>
  ul { border: 1px solid var(--rule); border-radius: var(--r2) }
  li { display: flex; align-items: center; gap: var(--s3); min-height: 30px; padding: 0 2px 0 10px }
  li + li { border-top: 1px solid var(--rule) }
  .mono { flex: 1; min-width: 0; padding: 4px 0; font-size: var(--t2); overflow-wrap: anywhere }
  .none { padding-top: 5px; color: var(--text2) }
</style>
