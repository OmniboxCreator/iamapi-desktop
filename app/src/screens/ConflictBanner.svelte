<script lang="ts">
  import { tick, untrack } from 'svelte'
  import Banner from '../components/Banner.svelte'
  import Button from '../components/Button.svelte'
  import { focusDocument } from '../lib/focus'
  import { type Key, t } from '../lib/i18n.svelte'
  import { useWorkspace } from '../lib/state/context'
  import type { OpenDocument } from '../lib/state/documents.svelte'

  let { doc, isComparing = $bindable() }: { doc: OpenDocument; isComparing: boolean } = $props()
  const ws = useWorkspace()

  let banner: HTMLElement | undefined = $state()

  $effect(() => {
    const text = doc.state === 'conflict' ? t('ui.conflict.text') : doc.state === 'deleted' ? t('ui.conflict.deleted') : ''
    if (text) untrack(() => ws.dialogs.announce(text))
  })
  // Un enregistrement refusé mène au choix qui le débloque.
  let refusals = untrack(() => ws.refusals)
  $effect(() => {
    if (ws.refusals === refusals) return
    refusals = ws.refusals
    banner?.querySelector('button')?.focus()
  })

  async function settle(choice: Promise<unknown>, said: Key) {
    if ((await ws.attempt(choice.then(() => true))) === null) return
    isComparing = false
    ws.say(said)
    await tick()
    focusDocument()
  }
  const keep = () => settle(ws.documents.keep(doc), 'ui.conflict.kept')
  const take = () => settle(ws.documents.revert(doc), 'ui.conflict.taken')
</script>

{#if doc.state === 'conflict'}
  <div bind:this={banner}><Banner icon="alert" tone="bad">
    {t('ui.conflict.text')}
    {#snippet actions()}
      <Button aria-pressed={isComparing} onclick={() => (isComparing = !isComparing)}>{isComparing ? t('ui.conflict.stop') : t('ui.conflict.compare')}</Button>
      <Button onclick={keep}>{t('ui.conflict.keep')}</Button>
      <Button onclick={take}>{t('ui.conflict.take')}</Button>
    {/snippet}
  </Banner></div>
{:else if doc.state === 'deleted'}
  <Banner icon="alert" tone="bad">
    {t('ui.conflict.deleted')}
    {#snippet actions()}<Button onclick={() => ws.save(doc)}>{t('ui.recreate.confirm')}</Button><Button onclick={() => ws.discard(doc.id)}>{t('ui.tab.close')}</Button>{/snippet}
  </Banner>
{/if}
