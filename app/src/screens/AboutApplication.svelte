<script lang="ts">
  import Button from '../components/Button.svelte'
  import { failureOf } from '../lib/api/failure'
  import { failureText, t } from '../lib/i18n.svelte'
  import { copy } from '../lib/state/actions'
  import { useWorkspace } from '../lib/state/context'

  const ws = useWorkspace()
  const folder = ws.api.dataFolder()
  let status = $state<'idle' | 'busy' | 'failed' | 'current' | 'available'>('idle')
  let version = $state('')

  async function check() {
    if (status === 'busy') return
    status = 'busy'
    try {
      version = (await ws.api.updateCheck()) ?? ''
      status = version ? 'available' : 'current'
    } catch {
      status = 'failed'
    }
  }
</script>

<dl class="settings">
  <dt>{t('ui.settings.version')}</dt><dd class="mono">{t('ui.app.name')} {ws.version}</dd>
  <dt>{t('ui.settings.updates')}</dt>
  <dd>
    <p>{t('ui.settings.updates_text')}</p>
    <div class="check">
      <Button disabled={status === 'busy'} onclick={check}>{t(status === 'busy' ? 'ui.settings.checking' : 'ui.settings.check')}</Button>
      <Button onclick={() => ws.attempt(ws.api.releasesOpen())}>{t('ui.settings.releases')}</Button>
    </div>
    <p role="status">
      {#if status === 'failed'}{t('ui.settings.update_failed')}
      {:else if status === 'current'}{t('ui.settings.current')}
      {:else if status === 'available'}{t('ui.settings.available', { version })}{/if}
    </p>
  </dd>
  <dt>{t('ui.settings.privacy')}</dt><dd>{t('ui.settings.privacy_text')}</dd>
  <dt>{t('ui.settings.folder')}</dt>
  <dd>
    {#await folder then path}
      <span class="path"><span class="mono">{path}</span><Button variant="icon" icon="copy" label={t('ui.settings.folder_copy')} onclick={() => copy(ws, path, t('ui.settings.folder_copied'))} /></span>
    {:catch reason}<span class="away">{failureText(failureOf(reason))}</span>{/await}
    <p class="note">{t('ui.settings.folder_text')}</p>
  </dd>
</dl>

<style>
  .check { display: flex; flex-wrap: wrap; gap: var(--s2); margin: var(--s2) 0 }
  dd { padding-top: 5px; line-height: 1.5 }
  .path { display: flex; align-items: flex-start; gap: var(--s3); margin: -3px 0 }
  .path .mono { min-width: 0; padding: 3px 0; overflow-wrap: anywhere }
  .away { color: var(--text2) }
</style>
