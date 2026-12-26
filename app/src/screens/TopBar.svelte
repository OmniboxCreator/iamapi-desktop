<script lang="ts">
  import Dialog from '../components/Dialog.svelte'
  import Button from '../components/Button.svelte'
  import Icon from '../components/Icon.svelte'
  import Keys from '../components/Keys.svelte'
  import TabBar from '../components/TabBar.svelte'
  import type { LanguageChoice, Theme } from '../lib/api'
  import { type Key, t } from '../lib/i18n.svelte'
  import { ariaOf, hint, keysOf } from '../lib/shortcuts'
  import { copy, newRequest, toggleLayout } from '../lib/state/actions'
  import { useWorkspace } from '../lib/state/context'
  import { showCookies, showSettings } from '../lib/state/sheets'

  let { isFirst }: { isFirst: boolean } = $props()
  const ws = useWorkspace()
  let supporting = $state(false)
  const project = 'github.com/OmniboxCreator/iamapi-desktop'

  function showMenu(event: MouseEvent) {
    const { theme, language } = ws.settings
    ws.popups.open({
      anchor: event.currentTarget as HTMLElement,
      label: t('ui.theme.menu'),
      items: [
        { id: 'theme:dark', group: t('ui.theme.title'), label: t('ui.theme.dark'), icon: 'dark', checked: theme === 'dark' },
        { id: 'theme:light', group: t('ui.theme.title'), label: t('ui.theme.light'), icon: 'light', checked: theme === 'light' },
        { id: 'theme:system', group: t('ui.theme.title'), label: t('ui.theme.system'), icon: 'system', checked: theme === 'system' },
        { id: 'language:fr', group: t('ui.language.title'), label: t('ui.language.french'), checked: language === 'fr' },
        { id: 'language:en', group: t('ui.language.title'), label: t('ui.language.english'), checked: language === 'en' },
        { id: 'language:system', group: t('ui.language.title'), label: t('ui.language.system'), checked: language === 'system' },
        { id: 'settings', group: t('ui.app.name'), label: t('ui.settings.title'), icon: 'settings', keys: keysOf('settings') },
        { id: 'cookies', group: t('ui.app.name'), label: t('ui.cookies.title'), icon: 'cookie', keys: keysOf('cookies') },
      ],
      pick: (id) => {
        if (id === 'settings') return showSettings(ws)
        if (id === 'cookies') return showCookies(ws)
        const [setting, value] = id.split(':')
        return ws.saveSettings(setting === 'theme' ? { theme: value as Theme } : { language: value as LanguageChoice })
      },
    })
  }
</script>

{#snippet create()}
  <span class="new"><Button variant="icon" icon="plus" label={t('ui.request.new')} shortcut="new" onclick={() => newRequest(ws)} /></span>
{/snippet}

<header>
  <div class={['brand', { alone: isFirst }]}>
    <svg viewBox="0 0 20 20" aria-hidden="true"><rect width="20" height="20" rx="5" /><path d="M5 6l4 4-4 4M11 14h4" /></svg>
    {t('ui.app.name')}
  </div>
  {#if isFirst}{@render create()}{:else}<TabBar after={create} />{/if}
  <div class="actions">
    {#if !isFirst}
      <button type="button" class="search" aria-keyshortcuts={ariaOf('search')} title={hint(t('ui.palette.open'), 'search')} onclick={() => (ws.isSearching = true)}>
        <Icon name="search" /><span class="label">{t('ui.palette.open')}</span><Keys keys={keysOf('search')} />
      </button>
      <span class="layout" role="group" aria-label={t('ui.layout.label')}>
        <Button variant="icon" icon="responseRight" label={t('ui.layout.right')} shortcut="layout" aria-pressed={ws.layout.position === 'right'} onclick={() => toggleLayout(ws, 'right')} />
        <Button variant="icon" icon="responseBottom" label={t('ui.layout.bottom')} shortcut="layout" aria-pressed={ws.layout.position === 'bottom'} onclick={() => toggleLayout(ws, 'bottom')} />
      </span>
      <span class="rule"></span>
    {/if}
    <Button variant="icon" icon="heart" label={t('ui.support.title')} aria-haspopup="dialog" onclick={() => (supporting = true)} />
    <Button variant="icon" icon={ws.settings.theme} label={t('ui.theme.menu')} aria-haspopup="menu" onclick={showMenu} />
  </div>
</header>

{#if supporting}
  <Dialog title={t('ui.support.title')} icon="heart" onclose={() => (supporting = false)}>
    <p>{t('ui.support.intro')}</p>
    <dl>
      {#each ['coffee', 'regular', 'individual', 'company', 'lead'] as tier (tier)}
        <div><dt>{t(`ui.support.${tier}` as Key)}</dt><dd>{t(`ui.support.price_${tier}` as Key)}</dd></div>
      {/each}
    </dl>
    <div class="support">
      <Button variant="strong" onclick={() => ws.attempt(ws.api.supportOpen({ github: false }))}>{t('ui.support.kofi')}</Button>
      <Button onclick={() => ws.attempt(ws.api.supportOpen({ github: true }))}>{t('ui.support.github')}</Button>
    </div>
    <p>{t('ui.support.logos')}</p>
    <p>{t('ui.support.message')}</p>
    <code>{project}</code>
    {#snippet footer()}
      <Button onclick={() => (supporting = false)}>{t('ui.action.close')}</Button>
      <Button variant="strong" onclick={() => copy(ws, project, t('ui.support.copied'))}>{t('ui.support.copy')}</Button>
    {/snippet}
  </Dialog>
{/if}

<style>
  dl > div { display: flex; justify-content: space-between; gap: 12px; padding: 5px 0; border-bottom: 1px solid var(--rule) }
  dd { color: var(--env-text); font-weight: 600; white-space: nowrap }
  code { user-select: text; overflow-wrap: anywhere }
  .support { display: flex; flex-wrap: wrap; gap: var(--s3) }
  header { grid-area: 2 / 1 / 3 / 4; display: flex; background: var(--bg0); min-width: 0 }
  .brand { width: var(--column); flex: none; display: flex; align-items: center; gap: var(--s3); padding: 0 var(--s4); font-weight: 600 }
  .brand.alone { width: auto; padding-right: var(--s5) }
  .brand svg { width: 20px; height: 20px }
  rect { fill: var(--env) }
  path { fill: none; stroke: var(--env-ink); stroke-width: 2.2; stroke-linecap: round; stroke-linejoin: round }
  .new { margin: 6px; flex: none }
  .actions { display: flex; align-items: center; gap: 2px; margin-left: auto; padding: 0 var(--s3); flex: none }
  .search { position: relative; display: flex; align-items: center; gap: var(--s3); height: 26px; padding: 0 6px 0 8px; margin-right: var(--s3); border: 1px solid var(--edge-strong); border-radius: var(--r2); color: var(--text2) }
  .search:hover { background: var(--bg3); color: var(--text) }
  .layout { display: flex }
  .rule { width: 1px; height: 16px; background: var(--rule); margin: 0 6px }
  /* La réponse est toujours en bas dans une fenêtre aussi étroite. */
  @media (max-width: 760px) { .layout, .rule { display: none } .brand { padding: 0 var(--s3) } }
  /* Le nom reste lu : seul l'affichage se resserre. */
  @media (max-width: 1240px) { .label { position: absolute; width: 1px; height: 1px; overflow: hidden; clip-path: inset(50%) } }
</style>
