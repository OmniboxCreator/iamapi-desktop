<script lang="ts">
  import Button from '../components/Button.svelte'
  import Icon from '../components/Icon.svelte'
  import Method from '../components/Method.svelte'
  import type { Exchange } from '../lib/api'
  import { environmentLook, paint } from '../lib/color'
  import { clock, t } from '../lib/i18n.svelte'
  import { clearRecent, reopen } from '../lib/state/actions'
  import { useWorkspace } from '../lib/state/context'

  // shortcut: envois de cette session seulement, gardés par la fenêtre ; l'historique sur disque est F-RESP-14, phase 3.
  const ws = useWorkspace()
  const { sends } = ws
  let isOpen = $state(true)
  const VISIBLE = 6

  const path = ({ address }: Exchange) => address.replace(/^\w+:\/\/[^/?]*/, '').split('?')[0] || '/'
  const environmentName = ({ environment }: Exchange) => environment?.name ?? t('ui.environment.none')
  const isShown = (exchange: Exchange) => ws.tabs.active !== null && sends.of(ws.tabs.active).shown?.response === exchange.response
</script>

{#if sends.recent.length}
  <section aria-label={t('ui.recent.title')}>
    <div class="title">
      <button type="button" aria-expanded={isOpen} onclick={() => (isOpen = !isOpen)}><span class={['chevron', { open: isOpen }]}><Icon name="right" /></span>{t('ui.recent.title')}</button>
      <Button variant="quiet" onclick={() => clearRecent(ws)}>{t('ui.recent.clear')}</Button>
    </div>
    {#if isOpen}
      {#each sends.recent.slice(0, VISIBLE) as recent (recent.exchange.response)}
        {const { exchange } = $derived(recent)}
        {const look = $derived(environmentLook(exchange.environment, ws.scheme))}
        <button
          type="button"
          class="send"
          aria-current={isShown(exchange) ? 'true' : undefined}
          title="{recent.name}, {environmentName(exchange)}, {clock(exchange.sentAt)}"
          {@attach paint(look)}
          onclick={() => reopen(ws, recent)}
        >
          <span class={exchange.status < 400 ? 'good' : 'bad'}>{exchange.status}</span>
          <span class="method"><Method method={exchange.method} /></span>
          <span class="path">{path(exchange)}</span>
          <span class="environment"><Icon name={look.icon} small /><span class="sr">{environmentName(exchange)}, </span></span>
          <span>{clock(exchange.sentAt)}</span>
        </button>
      {/each}
    {/if}
  </section>
{/if}

<style>
  section { flex: none; border-top: 1px solid var(--edge); padding-bottom: var(--s2) }
  .title { display: flex; align-items: center; height: 32px; padding: 0 6px 0 var(--s4); color: var(--text2) }
  .title > button { display: flex; align-items: center; gap: 4px; flex: 1; height: 26px; margin-left: -4px }
  .chevron { transition: transform var(--quick) }
  .chevron.open { transform: rotate(90deg) }
  .send { display: grid; grid-template-columns: 30px 50px minmax(0, 1fr) 20px auto; align-items: center; width: 100%; height: 24px; padding: 0 var(--s4); text-align: left; color: var(--text2); font: var(--t2)/1 var(--mono) }
  .send:hover { background: var(--bg3); color: var(--text) }
  .send[aria-current] { background: var(--bg4); color: var(--text) }
  .method { padding-left: 4px }
  .path { overflow: hidden; text-overflow: ellipsis; padding: 3px 0 }
  .environment { color: var(--env-text) }
  @media (max-height: 760px) { .send:nth-of-type(n + 5) { display: none } }
</style>
