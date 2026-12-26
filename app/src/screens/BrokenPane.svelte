<script lang="ts">
  import { untrack } from 'svelte'
  import Button from '../components/Button.svelte'
  import { t } from '../lib/i18n.svelte'
  import { openText } from '../lib/state/actions'
  import { useWorkspace } from '../lib/state/context'

  /** Le document a fait échouer l'affichage : l'erreur est au journal, le reste de la fenêtre continue. */
  let { reset }: { reset: () => void } = $props()
  const ws = useWorkspace()
  const broken = untrack(() => ws.doc)

  // Un autre onglet n'a pas à payer pour celui-ci.
  $effect(() => {
    if (ws.doc !== broken) untrack(reset)
  })

  async function leave() {
    if (broken && (await openText(ws, broken))) reset()
  }
</script>

<div class="broken" data-zone="request">
  <div>
    <h2>{t('ui.broken.title', { name: broken?.name ?? '' })}</h2>
    <p>{t('ui.broken.text')}</p>
  </div>
  {#if broken}
    <p class="buttons">
      <Button variant="strong" onclick={leave}>{t('ui.text.open')}</Button>
      <Button onclick={() => ws.close(broken.id)}>{t('ui.tab.close')}</Button>
    </p>
  {/if}
</div>

<style>
  .broken { height: 100%; padding: var(--s6) 24px; display: grid; align-content: start; gap: var(--s5); background: var(--bg2); border-top: 1px solid var(--edge) }
  h2 { font-size: var(--t5); line-height: 1.25 }
  p { max-width: 680px; margin-top: 6px; color: var(--text2) }
  .buttons { display: flex; gap: var(--s3) }
</style>
