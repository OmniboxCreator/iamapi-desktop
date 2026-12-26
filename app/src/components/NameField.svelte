<script lang="ts">
  type Props = {
    id: string
    label: string
    value: string
    /** Pourquoi ce nom est refusé : dit sous le champ, qui reprend le focus. */
    failure?: string
    readonly?: boolean
    onchange?: () => void
  }
  /** Nom demandé par un dialogue. */
  let { id, label, value = $bindable(), failure = '', readonly, onchange }: Props = $props()
  let input: HTMLInputElement
  $effect(() => {
    if (failure) input.focus()
  })
</script>

<label for={id}>{label}</label>
<div class="box"><input bind:this={input} {id} data-first bind:value autocomplete="off" spellcheck="false" {readonly} {onchange} aria-invalid={failure !== '' || undefined} aria-describedby={failure ? `${id}-failure` : undefined} {@attach (node) => node.select()} /></div>
{#if failure}<p class="note bad" id="{id}-failure" role="alert">{failure}</p>{/if}

<style>
  label { display: block; margin-bottom: 6px; color: var(--text2) }
</style>
