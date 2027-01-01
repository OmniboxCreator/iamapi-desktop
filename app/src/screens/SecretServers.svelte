<script lang="ts">
  import { tick } from 'svelte'
  import Button from '../components/Button.svelte'
  import type { AllowedServer, CollectionId } from '../lib/api'
  import { type Key, t } from '../lib/i18n.svelte'
  import { scopeName } from '../lib/state/actions'
  import { useWorkspace } from '../lib/state/context'

  let { collection }: { collection: CollectionId } = $props()
  const ws = useWorkspace()
  let rules = $state.raw<Array<AllowedServer> | null>(null)
  let isBusy = false
  let show: HTMLButtonElement | undefined = $state()
  /** Accords donnés à la collection entière ; les autres portées sont celles d'un secret. */
  const KINDS: Record<string, Key> = { scripts: 'ui.server.scripts', proxy: 'ui.server.proxy', session: 'ui.server.session', token: 'ui.server.token', profile: 'ui.server.profile', unchecked: 'ui.server.unchecked' }
  const about = ({ scope, name }: AllowedServer) =>
    Object.hasOwn(KINDS, scope) ? t(KINDS[scope]!, { name: name.replace(/\.yml$/, '') }) : `${name}, ${scopeName(scope, ws.collections.find((one) => one.id === collection)?.name ?? '')}`

  // Un second clic s'ignore : désactiver le bouton lui ferait perdre le clavier.
  async function load(rank?: number) {
    if (isBusy) return
    isBusy = true
    try {
      if (rank !== undefined) {
        const done = await ws.attempt(ws.api.serverRevoke({ collection, rank, shown: rules![rank]! }).then(() => true))
        if (!done) return
        ws.say('ui.server.revoked')
      }
      rules = await ws.attempt(ws.api.secretServers({ collection }))
      if (rank === undefined) return
      // Sa ligne n'est plus là : le clavier revient au bouton qui la montrait.
      await tick()
      show?.focus()
    } finally {
      isBusy = false
    }
  }
</script>

<Button bind:element={show} onclick={() => load()}>{t('ui.server.show')}</Button>
{#if rules?.length}
  <ul aria-label={t('ui.server.allowed')}>
    {#each rules as rule, rank (`${rule.scope} ${rule.name} ${rule.server} ${rank}`)}
      <li>
        <span><bdi>{about(rule)}</bdi><br /><bdi class="mono">{rule.server}</bdi></span>
        <Button variant="icon" icon="close" label={t('ui.server.revoke', { name: about(rule), server: rule.server })} onclick={() => load(rank)} />
      </li>
    {/each}
  </ul>
{:else if rules}
  <p>{t('ui.server.none')}</p>
{/if}

<style>
  li { display: flex; align-items: center; gap: var(--s3); padding: 5px 0; border-bottom: 1px solid var(--rule) }
  li span { flex: 1; min-width: 0; overflow-wrap: anywhere; font-size: var(--t2) }
  p { padding-top: 5px; color: var(--text2) }
</style>
