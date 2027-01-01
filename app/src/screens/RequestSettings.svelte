<script lang="ts">
  import Button from '../components/Button.svelte'
  import Icon from '../components/Icon.svelte'
  import Issues from '../components/Issues.svelte'
  import Segments from '../components/Segments.svelte'
  import type { FileText, InheritedNumber, InheritedSettings, InheritedSwitch, RequestSettings } from '../lib/api'
  import { type Key, number, t } from '../lib/i18n.svelte'
  import { hasTags, issuesAt, placeOf, readAt, writeAt } from '../lib/places'
  import { targetName } from '../lib/state/actions'
  import { verifyTls } from '../lib/state/compose'
  import { useWorkspace } from '../lib/state/context'
  import type { OpenDocument } from '../lib/state/documents.svelte'
  import SecretServers from './SecretServers.svelte'
  import AllowedFiles from './AllowedFiles.svelte'
  import AutomaticHeaders from './AutomaticHeaders.svelte'
  import ClientCertificates from './ClientCertificates.svelte'
  import CollectionProxy from './CollectionProxy.svelte'
  import TagsField from './TagsField.svelte'

  /** Réglages d'envoi. Absent ou `inherit` : celui du niveau au-dessus, et au bout, celui de l'application. */
  let { doc }: { doc: OpenDocument } = $props()
  const ws = useWorkspace()
  const field = $derived(placeOf(doc.kind, 'settings'))
  const settings = $derived((readAt(doc.value, field) ?? {}) as RequestSettings)

  type NumberName = 'timeout' | 'maxRedirects'
  type SwitchName = 'followRedirects' | 'encodeUrl' | 'forwardAuthorizationHeader'
  const NUMBERS: Array<{ name: NumberName; label: Key; unit: Key }> = [
    { name: 'timeout', label: 'ui.settings.timeout', unit: 'ui.settings.timeout_unit' },
    { name: 'maxRedirects', label: 'ui.settings.max_redirects', unit: 'ui.settings.max_redirects_unit' },
  ]
  const SWITCHES: Array<{ name: SwitchName; label: Key; text?: Key }> = [
    { name: 'followRedirects', label: 'ui.settings.follow_redirects' },
    { name: 'encodeUrl', label: 'ui.settings.encode_url', text: 'ui.settings.encode_url_text' },
    { name: 'forwardAuthorizationHeader', label: 'ui.settings.forward_auth', text: 'ui.settings.forward_auth_text' },
  ]
  const TITLES = { request: 'ui.settings.for_request', folder: 'ui.settings.for_folder', collection: 'ui.settings.for_collection', environment: 'ui.settings.for_request' } as const

  /** Ce que donnent les niveaux au-dessus. `null` : pas encore lu, ou illisible pour l'instant ; la saisie n'en dépend pas. */
  let inherited = $state.raw<InheritedSettings | null>(null)
  $effect(() => {
    // Relus avec les variables : le même événement annonce qu'un parent a changé.
    void ws.contexts.of(doc.id).variables
    let isCurrent = true
    ws.api.settingsInherited({ doc: doc.id }).then((read) => isCurrent && (inherited = read), () => {})
    return () => (isCurrent = false)
  })
  const placeName = ({ origin }: InheritedNumber | InheritedSwitch) => (origin ? targetName(ws, origin.path) : t('ui.settings.from_application'))
  const yesNo = (value: boolean) => t(value ? 'ui.settings.yes' : 'ui.settings.no')
  const SWITCH = { inherited: undefined, yes: true, no: false } as const
  const chosen = (name: SwitchName) => (typeof settings[name] !== 'boolean' ? 'inherited' : settings[name] ? 'yes' : 'no')

  /** Pour le serveur que vise l'environnement affiché. */
  const isChecked = $derived(ws.contexts.of(doc.id).preview?.verifyTls ?? true)

  /** `undefined` : retirer le réglage, donc en hériter. */
  const set = (name: keyof RequestSettings, value: unknown) => ws.documents.editValue(doc, (file) => writeAt(file, `${field}/${name}`, value))
  const written = (name: NumberName) => {
    const value = settings[name]
    return value === undefined || value === null || value === 'inherit' ? '' : String(value)
  }
  function type(name: NumberName, text: string) {
    const digits = text.trim()
    // Autre chose qu'un nombre reste tel quel : le cœur le signale au champ, rien n'est perdu.
    set(name, digits === '' ? undefined : /^\d+$/.test(digits) ? Number(digits) : digits)
  }
  function inherit(name: NumberName) {
    set(name, undefined)
    document.getElementById(`setting-${name}`)?.focus()
  }
</script>

{#snippet whole({ name, label, unit }: (typeof NUMBERS)[number])}
  {const above = $derived(inherited?.[name])}
  <dt><label for="setting-{name}">{t(label)}</label></dt>
  <dd>
    <span class="line">
      <span class="box"><input id="setting-{name}" class="mono" inputmode="numeric" autocomplete="off" value={written(name)} placeholder={above ? number(above.value) : t('ui.settings.inherited')} aria-invalid={issuesAt(doc.issues, `${field}/${name}`).length > 0 || undefined} aria-describedby="setting-{name}-above setting-{name}-note" oninput={(event) => type(name, event.currentTarget.value)} /></span>
      <span class="unit">{t(unit)}</span>
    </span>
    <div class="line above">
      {#if above}<p class="note" id="setting-{name}-above">{t('ui.settings.inherited_value', { value: number(above.value), place: placeName(above) })}</p>{/if}
      {#if written(name)}<span class="back"><Button variant="quiet" onclick={() => inherit(name)}>{t('ui.settings.inherit')}</Button></span>{/if}
    </div>
    <Issues issues={issuesAt(doc.issues, `${field}/${name}`)} place={field} id="setting-{name}-note" />
  </dd>
{/snippet}

{#snippet choice({ name, label, text }: (typeof SWITCHES)[number])}
  {const above = $derived(inherited?.[name])}
  <dt id="setting-{name}">{t(label)}</dt>
  <dd>
    <Segments
      labelledby="setting-{name}"
      items={[{ id: 'inherited', label: above ? t('ui.settings.inherited_choice', { value: yesNo(above.value).toLowerCase() }) : t('ui.settings.inherited') }, { id: 'yes', label: yesNo(true) }, { id: 'no', label: yesNo(false) }]}
      value={chosen(name)}
      onchange={(id) => set(name, SWITCH[id])}
    />
    {#if above}<p class="note">{t('ui.settings.inherited_from', { place: placeName(above) })}</p>{/if}
    {#if text}<p class="note">{t(text)}</p>{/if}
    <Issues issues={issuesAt(doc.issues, `${field}/${name}`)} place={field} />
  </dd>
{/snippet}

<div class="tools"><span>{t(TITLES[doc.kind])}</span></div>
<div class="scroll">
  <dl class="settings">
    {#if hasTags(doc.kind)}<TagsField {doc} />{/if}
    <!-- Même ordre que dans les réglages de l'application. -->
    {@render whole(NUMBERS[0]!)}
    {@render choice(SWITCHES[0]!)}
    {@render whole(NUMBERS[1]!)}
    {#each SWITCHES.slice(1) as other (other.name)}{@render choice(other)}{/each}
    <dt>{t('ui.settings.automatic')}</dt>
    <dd>
      <AutomaticHeaders {doc} omitted={(settings.omitHeaders ?? []) as Array<FileText>} inherited={inherited?.omitHeaders ?? []} onchange={(omitted) => set('omitHeaders', omitted)} />
      <p class="note">{t('ui.settings.automatic_text')}</p>
      <Issues issues={issuesAt(doc.issues, `${field}/omitHeaders`)} place={field} />
    </dd>
    {#if doc.kind === 'request'}
      <dt id="setting-tls">{t('ui.settings.tls')}</dt>
      <dd>
        <Segments labelledby="setting-tls" items={[{ id: 'yes', label: t('ui.settings.verify') }, { id: 'no', label: t('ui.settings.no_verify') }]} value={isChecked ? 'yes' : 'no'} onchange={(id) => verifyTls(ws, doc, id === 'yes')} />
        {#if !isChecked}<p class="note warning"><Icon name="alert" /><span>{t('ui.settings.no_verify_text')}</span></p>{/if}
        <p class="note">{ws.settings.verifyTls ? t('ui.settings.tls_text') : t('ui.settings.tls_application')}</p>
      </dd>
    {/if}
    {#if doc.kind === 'collection'}
      <CollectionProxy {doc} />
      <dt>{t('ui.certificates.title')}</dt>
      <dd class="whole"><ClientCertificates {doc} /></dd>
    {/if}
    {#if doc.kind === 'collection' && ws.collectionOf(doc)}
      <dt>{t('ui.server.allowed')}</dt>
      <dd>
        {#key ws.collectionOf(doc)!.id}
          <SecretServers collection={ws.collectionOf(doc)!.id} />
        {/key}
      </dd>
      <dt>{t('ui.files.allowed')}</dt>
      <dd><AllowedFiles collection={ws.collectionOf(doc)!} /></dd>
      {#if ws.collectionOf(doc)!.allowedCertificates.length}
        <dt>{t('ui.files.allowed_certificates')}</dt>
        <dd><AllowedFiles collection={ws.collectionOf(doc)!} certificate /></dd>
      {/if}
    {/if}
  </dl>
</div>

<style>
  dl { padding: var(--s4) 14px var(--s6) }
  /* Un formulaire dans le formulaire : il lui faut toute la largeur. */
  .whole { grid-column: 1 / -1 }
  .above:not(:empty) { margin-top: 4px }
  .above .note { margin: 0 }
  .back :global(button) { height: 20px; padding: 0 4px; font-size: var(--t2); color: var(--text); text-decoration: underline; text-underline-offset: 3px }
</style>
