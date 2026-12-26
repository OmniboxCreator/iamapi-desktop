<script lang="ts">
  import Banner from '../components/Banner.svelte'
  import Button from '../components/Button.svelte'
  import { failureText, plural, t } from '../lib/i18n.svelte'
  import { issuesElsewhere } from '../lib/places'
  import { openText } from '../lib/state/actions'
  import { useWorkspace } from '../lib/state/context'
  import type { OpenDocument } from '../lib/state/documents.svelte'

  /** Problèmes du fichier qu'aucun champ de cet écran ne porte : jamais passés sous silence. */
  let { doc }: { doc: OpenDocument } = $props()
  const ws = useWorkspace()
  const issues = $derived(issuesElsewhere(doc.kind, doc.issues))
</script>

{#if issues.length}
  <Banner icon="alert">
    {plural('ui.issues.elsewhere', issues.length)} {issues.map(failureText).join(' ')}
    {#snippet actions()}<Button onclick={() => openText(ws, doc)}>{t('ui.text.open')}</Button>{/snippet}
  </Banner>
{/if}
