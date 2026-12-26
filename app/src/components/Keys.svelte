<script lang="ts">
  import { labels, spoken } from '../lib/shortcuts'

  /** Noms de `KeyboardEvent.key`. `isSpoken` : rien d'autre ne les dit, comme `aria-keyshortcuts` sur un bouton. */
  let { keys, isSpoken = false }: { keys: Array<string>; isSpoken?: boolean } = $props()
</script>

<span aria-hidden="true">{#each labels(keys) as key, i (i)}<kbd>{key}</kbd>{/each}</span>{#if isSpoken}<span class="sr">{spoken(keys)}</span>{/if}
