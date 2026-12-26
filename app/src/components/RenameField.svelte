<script lang="ts">
  import { tick, untrack } from 'svelte'

  type Props = {
    name: string
    label: string
    onrename: (name: string) => unknown
    oncancel: () => void
    /** Pourquoi ce nom ne convient pas, à dire sous le champ, qui garde ce qui est tapé. Vide : il convient. */
    refuse?: (name: string) => string
  }
  /** Nom changé sur place : Entrée ou un clic ailleurs valide, Échap renonce. */
  let { name, label, onrename, oncancel, refuse = () => '' }: Props = $props()
  const id = $props.id()
  let failure = $state('')
  let text = $state(untrack(() => name))
  /** Entrée retire le champ, qui perd alors le focus : une seule réponse compte. */
  let isDone = false

  async function finish(isKept: boolean) {
    if (isDone) return
    const next = text.trim()
    const isNew = isKept && next !== '' && next !== name
    const refusal = isNew ? refuse(next) : ''
    isDone = !refusal
    if (isDone) return isNew ? onrename(next) : oncancel()
    // Vidée d'abord : la même raison deux fois de suite se relit.
    failure = ''
    await tick()
    failure = refusal
  }
  function onkeydown(event: KeyboardEvent) {
    // Les touches d'un champ ne sont pas celles de l'arbre.
    event.stopPropagation()
    if (event.key !== 'Enter' && event.key !== 'Escape') return
    event.preventDefault()
    void finish(event.key === 'Enter')
  }
  function open(input: HTMLInputElement) {
    input.focus({ preventScroll: true })
    input.select()
  }
</script>

<input bind:value={text} aria-label={label} aria-invalid={failure !== '' || undefined} aria-describedby={failure ? id : undefined} oninput={() => (failure = '')} spellcheck="false" autocomplete="off" {onkeydown} onblur={() => finish(true)} onclick={(event) => event.stopPropagation()} ondblclick={(event) => event.stopPropagation()} {@attach open} />
{#if failure}<span class="message bad" {id} role="alert">{failure}</span>{/if}

<style>
  input { flex: 1; min-width: 0; height: 100%; padding: 0 6px; background: var(--bg0); border: 1px solid var(--focus); border-radius: var(--r1); font-weight: 400; color: var(--text) }
  input:focus-visible { outline: none }
  input[aria-invalid]:not(:focus) { border-color: var(--bad) }
  .message { position: absolute; z-index: 4; top: calc(100% + 3px); left: 0; width: max-content; max-width: 100%; padding: 4px 8px; font-size: var(--t2); line-height: 1.4; white-space: normal; background: var(--bg3); border: 1px solid var(--edge-strong); border-radius: var(--r1); box-shadow: var(--shadow) }
</style>
