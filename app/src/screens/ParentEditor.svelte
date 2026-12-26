<script lang="ts">
  import type { OpenDocument } from '../lib/state/documents.svelte'
  import RequestPane from './RequestPane.svelte'

  /** Ce qu'un dossier ou la collection transmet à ses requêtes, avec les volets d'une requête. */
  let { doc }: { doc: OpenDocument } = $props()
</script>

<div class="editor"><RequestPane {doc} onposition={() => {}} /></div>

<style>
  .editor { flex: 1 0 0; min-height: 240px; display: grid }
</style>
