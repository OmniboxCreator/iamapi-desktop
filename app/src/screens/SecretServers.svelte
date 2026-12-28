<script lang="ts">
  import Button from '../components/Button.svelte'
  import type { CollectionId } from '../lib/api'
  import { t } from '../lib/i18n.svelte'
  import { useWorkspace } from '../lib/state/context'

  type Rule = [string, string, string]
  let { collection }: { collection: CollectionId } = $props()
  const ws = useWorkspace()
  let rules = $state<Rule[] | null>(null)
  let busy = $state(false)

  async function load(remove?: Rule) {
    if (busy) return
    busy = true
    try {
      if (remove) {
        const [scope, name, server] = remove
        const done = await ws.attempt(ws.api.serverRevoke({ collection, scope, name, server }).then(() => true))
        if (!done) return
        ws.say('ui.server.revoked')
      }
      rules = await ws.attempt(ws.api.secretServers({ collection }))
    } finally {
      busy = false
    }
  }
</script>

<Button disabled={busy} onclick={() => load()}>{t('ui.server.show')}</Button>
{#if rules?.length}
  <ul aria-label={t('ui.server.allowed')}>
    {#each rules as [scope, name, server]}
      <li>
        <span class="mono"><bdi>{scope}</bdi> <strong><bdi>{name}</bdi></strong><br /><bdi>{server}</bdi></span>
        <Button variant="icon" icon="close" disabled={busy} label={t('ui.server.revoke', { name: [scope, name].filter(Boolean).join(' '), server })} onclick={() => load([scope, name, server])} />
      </li>
    {/each}
  </ul>
{:else if rules}
  <p>{t('ui.server.none')}</p>
{/if}

<style>
  li { display: flex; align-items: center; gap: var(--s3); padding: 5px 0; border-bottom: 1px solid var(--rule) }
  .mono { flex: 1; min-width: 0; overflow-wrap: anywhere; font-size: var(--t2) }
  p { padding-top: 5px; color: var(--text2) }
</style>
