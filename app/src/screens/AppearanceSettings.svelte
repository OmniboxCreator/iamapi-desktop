<script lang="ts">
  import Button from '../components/Button.svelte'
  import Segments from '../components/Segments.svelte'
  import { t } from '../lib/i18n.svelte'
  import { zoom, ZOOM } from '../lib/state/actions'
  import { useWorkspace } from '../lib/state/context'

  /** Tout s'applique et s'écrit au clic : le dialogue sait revenir en arrière. */
  const ws = useWorkspace()
</script>

<p class="lead">{t('ui.settings.immediate')}</p>
<dl class="settings">
  <dt id="look-theme">{t('ui.theme.title')}</dt>
  <dd>
    <Segments
      labelledby="look-theme"
      items={[{ id: 'dark', label: t('ui.theme.dark'), icon: 'dark' }, { id: 'light', label: t('ui.theme.light'), icon: 'light' }, { id: 'system', label: t('ui.theme.system'), icon: 'system' }]}
      value={ws.settings.theme}
      onchange={(theme) => ws.saveSettings({ theme })}
    />
  </dd>
  <dt id="look-language">{t('ui.language.title')}</dt>
  <dd>
    <Segments
      labelledby="look-language"
      items={[{ id: 'fr', label: t('ui.language.french') }, { id: 'en', label: t('ui.language.english') }, { id: 'system', label: t('ui.language.system') }]}
      value={ws.settings.language}
      onchange={(language) => ws.saveSettings({ language })}
    />
  </dd>
  <dt id="look-zoom">{t('ui.settings.zoom')}</dt>
  <dd class="line">
    <span class="zoom" role="group" aria-labelledby="look-zoom">
      <Button variant="icon" icon="minus" label={t('ui.settings.zoom_out')} shortcut="zoomOut" aria-disabled={ws.settings.zoom <= ZOOM.min || undefined} onclick={() => zoom(ws, -1)} />
      <output class="mono">{t('ui.unit.percent', { value: ws.settings.zoom })}</output>
      <Button variant="icon" icon="plus" label={t('ui.settings.zoom_in')} shortcut="zoomIn" aria-disabled={ws.settings.zoom >= ZOOM.max || undefined} onclick={() => zoom(ws, 1)} />
    </span>
    {#if ws.settings.zoom !== 100}<Button variant="quiet" onclick={() => zoom(ws, 0)}>{t('ui.settings.zoom_reset')}</Button>{/if}
  </dd>
  <dt>{t('ui.settings.tabs')}</dt>
  <dd>
    <label class="check"><input type="checkbox" checked={ws.settings.temporaryTabs} onchange={(event) => ws.saveSettings({ temporaryTabs: event.currentTarget.checked })} />{t('ui.settings.temporary')}</label>
    <p class="note">{t('ui.settings.temporary_text')}</p>
  </dd>
</dl>

<style>
  .lead { margin-bottom: var(--s5); color: var(--text2) }
  .zoom { display: inline-flex; align-items: center; height: 30px; padding: 0 1px; border: 1px solid var(--edge-strong); border-radius: var(--r2) }
  output { min-width: 56px; text-align: center }
  .check { display: flex; align-items: center; gap: var(--s3); min-height: 30px; cursor: pointer }
  .note { margin-top: 0 }
</style>
