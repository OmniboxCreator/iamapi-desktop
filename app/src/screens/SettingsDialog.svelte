<script lang="ts">
  import { untrack } from 'svelte'
  import Button from '../components/Button.svelte'
  import Dialog from '../components/Dialog.svelte'
  import Keys from '../components/Keys.svelte'
  import PaneTabs from '../components/PaneTabs.svelte'
  import { failureOf } from '../lib/api/failure'
  import { failureText, type Key, t } from '../lib/i18n.svelte'
  import { type Field, readForm, type Section, toForm } from '../lib/settings'
  import { useWorkspace } from '../lib/state/context'
  import AboutApplication from './AboutApplication.svelte'
  import AppearanceSettings from './AppearanceSettings.svelte'
  import CertificateSettings from './CertificateSettings.svelte'
  import ProxySettings from './ProxySettings.svelte'
  import SendingSettings from './SendingSettings.svelte'

  /** Réglages de l'application. L'apparence change tout de suite ; l'envoi et le proxy, une fois enregistrés. */
  let props: { section: Section; field: Field | null } = $props()
  const { section, field } = untrack(() => props)
  const ws = useWorkspace()
  const before = untrack(() => ws.settings)
  let shown = $state<Section>(section)
  let form = $state(toForm(before))
  /** Les refus ne se montrent qu'après un essai : un champ à moitié tapé n'est pas une faute. */
  let isTried = $state(false)
  const read = $derived(readForm(form, before))
  const problems = $derived(isTried ? read.problems : {})
  let failure = $state('')
  /** Les boutons restent actifs : éteint, celui qui a le focus le perdrait. */
  let isSaving = false
  let proxy: ReturnType<typeof ProxySettings> | undefined = $state()
  let certificates: ReturnType<typeof CertificateSettings> | undefined = $state()
  let content: HTMLElement | undefined = $state()

  const PLACES: Record<Field, Section> = { globalVariables: 'sending', timeout: 'sending', maxRedirects: 'sending', mode: 'proxy', host: 'proxy', port: 'proxy', username: 'proxy', script: 'proxy', certificates: 'certificates' }
  const wrongIn = (place: Section) => Object.keys(problems).filter((name) => PLACES[name as Field] === place).length
  const SECTIONS: Array<{ id: Section; label: Key }> = [
    { id: 'look', label: 'ui.settings.look' },
    { id: 'sending', label: 'ui.settings.sending' },
    { id: 'proxy', label: 'ui.settings.proxy' },
    { id: 'certificates', label: 'ui.settings.certificates_tab' },
    { id: 'about', label: 'ui.settings.about' },
  ]

  /** Annuler rend tout ce qui a changé depuis l'ouverture, zoom compris. Trop tard si l'enregistrement est parti. */
  function cancel() {
    ws.sheet = null
    if (!isSaving && ws.settings !== before) void ws.saveSettings(before)
  }

  async function save() {
    if (isSaving) return
    isTried = true
    failure = ''
    const [wrong] = Object.keys(read.problems) as Array<Field>
    if (wrong) {
      shown = PLACES[wrong]
      return requestAnimationFrame(() => content?.querySelector<HTMLElement>('[aria-invalid=true]')?.focus())
    }
    isSaving = true
    try {
      const typed = certificates!.passphrases()
      const clientCertificates = read.change.clientCertificates.map((one) => ({ ...one, passphrase: typed[one.id] ?? null }))
      await ws.writeSettings({ ...read.change, clientCertificates }, proxy!.password())
      ws.sheet = null
      ws.say('ui.settings.saved')
      // L'aperçu dit si un script choisira le proxy.
      void ws.refreshContext()
    } catch (reason) {
      failure = failureText(failureOf(reason))
      // Refermé entre-temps : la barre d'état le dit à sa place.
      if (!ws.sheet) ws.dialogs.fail(failure)
    } finally {
      isSaving = false
    }
  }
</script>

<Dialog title={t('ui.settings.title')} icon="settings" size="tall" onclose={cancel} onsubmit={save}>
  <div class="tabs"><PaneTabs label={t('ui.settings.title')} prefix="settings" items={SECTIONS.map(({ id, label }) => ({ id, label: t(label), issues: wrongIn(id) }))} value={shown} onchange={(id) => (shown = id)} /></div>
  <!-- Toutes les rubriques restent dans la page : ce qui est tapé dans l'une ne se perd pas en passant à l'autre. -->
  <div class="sections" bind:this={content}>
    {#each SECTIONS as { id } (id)}
      <div class="section" role="tabpanel" id={shown === id ? 'settings-panel' : undefined} aria-labelledby="settings-{id}" hidden={shown !== id}>
        {#if id === 'look'}<AppearanceSettings />{:else if id === 'sending'}<SendingSettings bind:form {problems} {field} />{:else if id === 'proxy'}<ProxySettings bind:this={proxy} bind:form {problems} {field} />{:else if id === 'certificates'}<CertificateSettings bind:this={certificates} bind:form {problems} />{:else}<AboutApplication />{/if}
      </div>
    {/each}
  </div>
  {#if failure}<p class="note bad" role="alert">{failure}</p>{/if}
  {#snippet footer()}
    <Button onclick={cancel}>{t('ui.action.cancel')}<Keys keys={['Escape']} /></Button>
    <Button type="submit" variant="strong">{t('ui.action.save')}<Keys keys={['Enter']} /></Button>
  {/snippet}
</Dialog>

<style>
  .tabs { flex: none; display: flex; height: var(--bar); margin: 0 calc(-1 * var(--s5)); padding: 0 6px; border-bottom: 1px solid var(--rule) }
  .sections { flex: 1; min-height: 0; margin: 0 calc(-1 * var(--s5)); overflow: auto; background: var(--bg2); border-bottom: 1px solid var(--rule); container-type: inline-size }
  .section { padding: var(--s5) var(--s5) var(--s6) }
  .bad { flex: none }
</style>
