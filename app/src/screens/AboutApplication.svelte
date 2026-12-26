<script lang="ts">
  import Button from '../components/Button.svelte'
  import { failureOf } from '../lib/api/failure'
  import { failureText, type Key, t } from '../lib/i18n.svelte'
  import { copy } from '../lib/state/actions'
  import { useWorkspace } from '../lib/state/context'

  const ws = useWorkspace()
  const folder = ws.api.dataFolder()
  const TEXTS: Array<[Key, Key]> = [['ui.settings.updates', 'ui.settings.updates_text'], ['ui.settings.privacy', 'ui.settings.privacy_text']]
</script>

<dl class="settings">
  <dt>{t('ui.settings.version')}</dt><dd class="mono">{t('ui.app.name')} {ws.version}</dd>
  {#each TEXTS as [title, text] (title)}<dt>{t(title)}</dt><dd>{t(text)}</dd>{/each}
  <dt>{t('ui.settings.folder')}</dt>
  <dd>
    {#await folder then path}
      <span class="path"><span class="mono">{path}</span><Button variant="icon" icon="copy" label={t('ui.settings.folder_copy')} onclick={() => copy(ws, path, t('ui.settings.folder_copied'))} /></span>
    {:catch reason}<span class="away">{failureText(failureOf(reason))}</span>{/await}
    <p class="note">{t('ui.settings.folder_text')}</p>
  </dd>
</dl>

<style>
  dd { padding-top: 5px; line-height: 1.5 }
  .path { display: flex; align-items: flex-start; gap: var(--s3); margin: -3px 0 }
  .path .mono { min-width: 0; padding: 3px 0; overflow-wrap: anywhere }
  .away { color: var(--text2) }
</style>
