<script lang="ts">
  import Button from '../components/Button.svelte'
  import Icon from '../components/Icon.svelte'
  import Keys from '../components/Keys.svelte'
  import Method from '../components/Method.svelte'
  import VariableField from '../components/VariableField.svelte'
  import type { RequestFile } from '../lib/api'
  import { failureText, t } from '../lib/i18n.svelte'
  import { isReadableProxy } from '../lib/exchange'
  import { ariaOf, hint, keysOf } from '../lib/shortcuts'
  import { issuesAt, toldIn } from '../lib/places'
  import { cancelSend, copy, openCurl, saveActive, secretsHeldBack, send, sendLabel } from '../lib/state/actions'
  import { allowProxy } from '../lib/state/compose'
  import { useWorkspace } from '../lib/state/context'
  import type { OpenDocument } from '../lib/state/documents.svelte'
  import { showEnvironments } from '../lib/state/environments'
  import { showSettings } from '../lib/state/sheets'
  import { methodOf, requestFile } from '../lib/state/workspace.svelte'
  import { fromVariables } from '../lib/template'
  import { paramsOf, readParams, withParams } from '../lib/url'

  let { doc }: { doc: OpenDocument } = $props()
  const ws = useWorkspace()
  const file = $derived(requestFile(doc))
  const url = $derived(String(file.http?.url ?? ''))
  const method = $derived(methodOf(doc))
  const context = $derived(ws.contexts.of(doc.id))
  const address = $derived(context.preview?.address || url)
  const isSending = $derived(ws.sends.of(doc.id).current !== null)
  /** Ce qui empêche l'envoi vient de l'adresse. */
  const isWrong = $derived(url !== '' && context.failure?.field === '/http/url')
  const missing = $derived(context.preview?.missing ?? [])
  const isIncomplete = $derived(missing.some((variable) => variable.usedIn.includes('address')))
  /** Refus dont un volet montre déjà le champ : ici, un renvoi suffit. */
  const elsewhere = $derived(url && context.failure ? toldIn(context.failure) : null)
  /** Ce qui ne va pas, tel qu'écrit sous l'adresse. */
  const trouble = $derived.by(() => {
    const [issue] = [...issuesAt(doc.issues, '/http/url'), ...issuesAt(doc.issues, '/http/method')]
    if (issue) return failureText(issue)
    if (!url || elsewhere) return ''
    if (context.failure) return failureText(context.failure)
    const names = missing.map((variable) => `{{${variable.name}}}`).join(', ')
    const heldBack = missing.length && missing.every((variable) => variable.secret) ? secretsHeldBack(ws, doc) : null
    if (heldBack) return t('ui.request.held_back', { names, reason: heldBack })
    return missing.length ? t('ui.request.missing', { environment: ws.environmentName, names }) : ''
  })
  // Une fois la frappe posée, et seulement pour l'adresse ou un fichier joint : le reste se dit à l'envoi.
  $effect(() => {
    const isFile = context.failure?.code.startsWith('request.file_')
    const said = isFile ? failureText(context.failure!) : isWrong || isIncomplete ? trouble : ''
    if (!said) return
    const timer = setTimeout(() => ws.dialogs.announce(said), 1000)
    return () => clearTimeout(timer)
  })
  const hasEnvironments = $derived((ws.collection?.environments.length ?? 0) > 0)
  const METHODS = ['GET', 'POST', 'PUT', 'PATCH', 'DELETE', 'HEAD', 'OPTIONS']

  const setUrl = (next: string) =>
    ws.documents.editValue<RequestFile>(doc, (old) => {
      const { http = {} } = old
      return { ...old, http: withParams(http, next, readParams(next, paramsOf(String(http.url ?? ''), http.params ?? []))) }
    })
  const setMethod = (next: string) => ws.documents.editValue<RequestFile>(doc, (old) => ({ ...old, http: { ...old.http, method: next } }))

  function showMethods(event: MouseEvent) {
    ws.popups.open({
      anchor: event.currentTarget as HTMLElement,
      label: t('ui.method.menu'),
      items: METHODS.map((name) => ({ id: name, label: name, method: name, checked: name === method })),
      pick: setMethod,
    })
  }

  /** Écrit par la collection, donc peut-être par quelqu'un d'autre. */
  const proxy = $derived(context.preview?.proxy?.fromCollection ? context.preview.proxy : null)
  const isReadable = $derived(proxy !== null && isReadableProxy(proxy.address))
  /** Un accord porte sur un hôte et un port que l'on lit. */
  const canAllow = $derived(proxy !== null && !proxy.allowed && isReadable && missing.length === 0)

  /** Une commande cURL s'ouvre à part : la requête affichée n'est jamais remplacée. */
  function onpaste(event: ClipboardEvent) {
    const text = event.clipboardData?.getData('text/plain') ?? ''
    if (!/^\s*curl\s/i.test(text)) return
    event.preventDefault()
    void openCurl(ws, text)
  }
</script>

<section aria-label={t('ui.request.address_zone')} data-zone="address">
  <div class="command">
    <div class="address box">
      <button type="button" class="method" aria-haspopup="menu" aria-label={t('ui.method.change', { method })} onclick={showMethods}><Method {method} /><Icon name="down" /></button>
      <VariableField value={url} label={t('ui.request.address')} variables={context.variables} placeholder="https://" invalid={isWrong || isIncomplete} describedby={trouble ? 'address-failure' : undefined} onchange={setUrl} {onpaste} onenter={() => send(ws)} />
    </div>
    <div class="target">
      {#if hasEnvironments}
        <button type="button" class="environment" id="environment" aria-haspopup="menu" aria-label={t('ui.environment.change', { name: ws.environmentName })} aria-keyshortcuts={ariaOf('environment')} data-tip="{ws.environmentName}. {hint(t('ui.environment.change_short'), 'environment')}" data-tip-side="above" onclick={(event) => showEnvironments(ws, event.currentTarget)}>
          <Icon name={ws.look.icon} /><span class="names">{ws.environmentName}</span><Icon name="down" />
        </button>
      {/if}
      <!-- Un seul bouton, qui garde le focus. Le second clic d'un double clic n'annule pas ce que le premier envoie. -->
      <button
        type="button"
        class={['send', { alone: !hasEnvironments, cancel: isSending }]}
        aria-keyshortcuts={ariaOf(isSending ? 'cancel' : 'send')}
        onclick={(event) => event.detail < 2 && (isSending ? cancelSend(ws) : send(ws))}
      >
        <span class="names">{isSending ? t('ui.action.cancel') : sendLabel(ws)}</span> <Keys keys={keysOf(isSending ? 'cancel' : 'send')} />
      </button>
    </div>
  </div>
  <div class="echo">
    <Icon name="arrow" />
    <span class="sr">{t('ui.request.real_address')}</span>
    <span class="real" data-tip={address}>
      {#if !url}{t('ui.request.type_address')}{:else}{#each fromVariables(url, address) as part, i (i)}<span class={{ value: part.isVariable }}>{part.text}</span>{/each}{/if}
    </span>
    {#if url}
      <Button variant="icon" icon="copy" label={t('ui.request.copy_address')} title={undefined} data-tip="{t('ui.request.copy_address')} {address}" onclick={() => copy(ws, address, t('ui.request.address_copied'))} />
    {/if}
    {#if !((context.preview?.verifyTls ?? true) && ws.settings.verifyTls) && !address.startsWith('http://')}
      <!-- Mène au réglage qui coupe ce contrôle : celui de toutes les requêtes passe avant. -->
      <button type="button" class="alert warn" data-tip={t(ws.settings.verifyTls ? 'ui.request.unverified_text' : 'ui.request.unverified_all_text')} onclick={() => (ws.settings.verifyTls ? (ws.requestTab = 'settings') : showSettings(ws, 'sending'))}><Icon name="unlock" /><span class="names">{t('ui.request.unverified')}</span></button>
    {/if}
    {#if context.preview?.ignored?.some(item => item !== 'externalSecrets')}
      {const enabled = $derived(!!ws.scriptScope(doc))}
      <button type="button" class={['alert', { warn: !enabled }]} onclick={() => (ws.requestTab = 'scripts')}>
        <Icon name={enabled ? 'check' : 'alert'} /><span class="names">{t(enabled ? 'ui.scripts.active' : 'ui.scripts.skipped')}</span>
      </button>
    {/if}
    {#if proxy?.allowed}
      {const text = $derived(t('ui.request.collection_proxy', { address: proxy.address }))}
      <span class="alert" data-tip={text}><Icon name="server" /><span class="names">{text}</span></span>
    {/if}
    {#if context.preview?.proxyByScript}
      <span class="alert" data-tip={t('ui.request.script_proxy_text')}><Icon name="server" /><span class="names">{t('ui.request.script_proxy')}</span></span>
    {/if}
    {#if elsewhere}
      <button type="button" class="alert bad" onclick={() => (ws.requestTab = elsewhere)}><Icon name="alert" /><span class="names">{t('ui.request.trouble_in', { part: t(`ui.request.${elsewhere}`) })}</span></button>
    {/if}
    {#if trouble}<span class="alert bad" id="address-failure" data-tip={trouble}><Icon name="alert" /><span class="names">{trouble}</span></span>{/if}
    {#if doc.isModified || doc.path === null}
      <span class="push"><Button variant="quiet" icon="save" shortcut="save" onclick={() => saveActive(ws)}>{t('ui.action.save')}</Button></span>
    {/if}
  </div>
  {#if proxy && !proxy.allowed}
    <!-- Sur sa propre ligne, jamais coupé : on n'accepte pas ce qu'on ne voit pas, et la fin d'un nom dit chez qui il mène. -->
    <div class="consent">
      <p class="warn" id="proxy-consent"><Icon name="alert" /><span>{t(isReadable ? 'ui.request.new_proxy' : 'ui.request.masked_proxy', { address: proxy.address })}</span></p>
      {#if canAllow}<Button aria-describedby="proxy-consent" onclick={() => allowProxy(ws, doc)}>{t('ui.request.allow_proxy')}</Button>{/if}
    </div>
  {/if}
</section>

<style>
  section { container-type: inline-size; flex: none; background: var(--bg3); border-bottom: 1px solid var(--edge) }
  .command { display: flex; gap: var(--s3); padding: 8px var(--s3) 0 }
  .address { flex: 1; min-width: 0; height: 32px }
  .method { display: flex; align-items: center; gap: 4px; align-self: stretch; padding: 0 6px 0 10px; border-right: 1px solid var(--rule) }
  .method :global(span) { font-size: var(--t3) }
  .method :global(svg) { color: var(--text3) }
  .target { display: flex; flex: none; height: 32px }
  .environment { display: flex; align-items: center; gap: 6px; max-width: 220px; padding: 0 6px 0 10px; background: var(--env-tint); color: var(--env-text); border: 1px solid var(--env-line); border-right: 0; border-radius: var(--r2) 0 0 var(--r2); font-weight: 600 }
  .environment:hover { color: var(--text) }
  .send { display: flex; align-items: center; justify-content: center; gap: var(--s3); min-width: 132px; padding: 0 10px 0 12px; background: var(--env); color: var(--env-ink); border: 1px solid var(--env-line); border-radius: 0 var(--r2) var(--r2) 0; font-weight: 700 }
  .send.alone { border-radius: var(--r2) }
  .send :global(kbd) { color: inherit; border-color: currentColor }
  .send:hover { text-decoration: underline; text-underline-offset: 3px }
  .environment:focus-visible, .send:focus-visible { position: relative; z-index: 1; outline-offset: 2px }
  .cancel { background: var(--bg2); color: var(--text) }
  .echo { display: flex; align-items: center; gap: 6px; height: 28px; padding: 0 var(--s3) 0 18px; color: var(--text2); font: var(--t2)/1 var(--mono); font-variant-ligatures: none }
  .echo > :global(svg) { color: var(--text3) }
  .real { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; padding: 4px 0 }
  .value { color: var(--env-text) }
  /* L'avertissement cède d'abord : l'adresse réelle est ce que cette ligne doit montrer. */
  .alert { display: flex; align-items: center; gap: 6px; flex-shrink: 5; min-width: 110px; white-space: nowrap; margin-left: var(--s3) }
  button.alert { height: 24px; font: inherit; text-decoration: underline; text-underline-offset: 3px }
  .names { min-width: 0; padding: 4px 0; overflow: hidden; text-overflow: ellipsis }
  .consent { display: flex; flex-wrap: wrap; align-items: center; gap: 4px var(--s4); padding: 0 var(--s3) 7px 18px; font-size: var(--t2) }
  .consent p { display: flex; gap: 6px; max-width: 100%; line-height: 1.5 }
  .consent p > :global(svg) { flex: none; margin-top: 2px }
  .consent span { min-width: 0; font-family: var(--mono); font-variant-ligatures: none; overflow-wrap: anywhere }
  .consent :global(button) { height: 24px }
  .push :global(button) { height: 24px; font-family: var(--ui) }
  /* Zoom fort ou petite fenêtre : l'adresse garde une rangée entière, l'envoi passe dessous. */
  @container (max-width: 560px) {
    .command { flex-wrap: wrap }
    .address { flex: 1 1 100% }
    .target, .send { flex: 1; min-width: 0 }
    .environment { max-width: 50% }
    .echo :global(.push kbd) { display: none }
  }
</style>
