<script lang="ts">
  import { tick } from 'svelte'
  import { failureText, t } from '../lib/i18n.svelte'
  import { fileFailure } from '../lib/places'
  import { allowFile } from '../lib/state/compose'
  import { useWorkspace } from '../lib/state/context'
  import type { OpenDocument } from '../lib/state/documents.svelte'
  import Button from './Button.svelte'
  import Icon from './Icon.svelte'

  /** Pourquoi le cœur refuse le fichier que désigne ce pointeur, ou un de ceux qu'il contient. L'accord porte sur lui seul. */
  let { doc, field, id }: { doc: OpenDocument; field: string | null; id?: string } = $props()
  const ws = useWorkspace()
  /** Accepté, ce bouton part avec le refus : le focus revient au chemin dont il parlait. */
  async function allow() {
    const path = id ? document.querySelector<HTMLElement>(`[aria-describedby~="${id}"]`) : null
    if (!(await allowFile(ws, doc))) return
    await tick()
    path?.focus()
  }
  const failure = $derived(fileFailure(ws.contexts.of(doc.id).failure, field))
</script>

{#if failure}
  <div class="trouble bad">
    <div class="said">
      <Icon name="alert" small />
      <p {id}>{failureText(failure)}{#if failure.code === 'request.file_data'}{' '}{t('ui.files.never')}{/if}</p>
    </div>
    {#if failure.code === 'request.file_outside'}<Button onclick={allow}>{t('ui.advice.allow_file')}</Button>{/if}
  </div>
{/if}

<style>
  .trouble { display: flex; flex-wrap: wrap; align-items: flex-start; gap: 6px; padding: 2px 8px 8px 10px; font-size: var(--t2); line-height: 1.4 }
  /* Le bouton passe seul à la ligne : l'icône reste devant son texte. */
  .said { display: flex; flex: 1 1 200px; gap: 6px; min-width: 0 }
  .said > :global(svg) { margin-top: 1px }
  p { min-width: 0; overflow-wrap: anywhere }
  .trouble :global(button) { height: 24px; color: var(--text) }
</style>
