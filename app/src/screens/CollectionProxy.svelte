<script lang="ts">
  import AuthField from '../components/AuthField.svelte'
  import Button from '../components/Button.svelte'
  import Issues from '../components/Issues.svelte'
  import Segments from '../components/Segments.svelte'
  import type { ParentFile, ProxyProtocol } from '../lib/api'
  import { type Key, t } from '../lib/i18n.svelte'
  import { PROXY, proxyChoice, proxyOf, withProxy } from '../lib/network'
  import { issuesAt, writeAt, writeOrDrop } from '../lib/places'
  import { PROTOCOLS, USUAL_PORT } from '../lib/settings'
  import { useWorkspace } from '../lib/state/context'
  import type { OpenDocument } from '../lib/state/documents.svelte'

  /** Proxy que la collection écrit pour toutes ses requêtes, à la place de celui des réglages d'IamApi. */
  let { doc }: { doc: OpenDocument } = $props()
  const ws = useWorkspace()
  const BASE = `${PROXY}/config`
  const proxy = $derived(proxyOf(doc.value))
  const choice = $derived(proxyChoice(proxy))
  const config = $derived(proxy?.config ?? {})
  const protocol = $derived(String(config.protocol || 'http').toLowerCase())
  const isOff = $derived(config.auth?.disabled === true)
  const text = (value: unknown) => String(value ?? '')

  const edit = (change: (file: ParentFile) => ParentFile) => ws.documents.editValue<ParentFile>(doc, change)
  /** Vide, un champ facultatif quitte le fichier. */
  const set = (name: string, value: unknown) => edit((file) => writeOrDrop(file, `${BASE}/${name}`, value === '' ? undefined : value))
  const isOwn = () => proxyChoice(proxyOf(doc.value)) === 'own'
  function place(reference: string): boolean {
    if (isOwn()) edit((file) => writeAt(file, `${BASE}/auth/password`, reference))
    return isOwn()
  }
</script>

{#snippet field(name: string, label: Key, value: unknown, onchange: (text: string) => void, more: { placeholder?: string; note?: Key } = {})}
  <AuthField {doc} base={BASE} {name} label={t(label)} value={text(value)} {onchange} placeholder={more.placeholder} note={more.note && t(more.note)} />
{/snippet}

<dt id="collection-proxy">{t('ui.settings.proxy')}</dt>
<dd>
  <Segments labelledby="collection-proxy" items={[{ id: 'inherit', label: t('ui.settings.proxy_inherited') }, { id: 'off', label: t('ui.settings.proxy_off') }, { id: 'own', label: t('ui.settings.proxy_own') }]} value={choice} onchange={(id) => id === choice || edit((file) => withProxy(file, id))} />
  <p class="note">{t(`ui.settings.proxy_for.${choice}`)}</p>
  <Issues issues={issuesAt(doc.issues, PROXY).filter(({ field }) => !field?.startsWith(BASE))} place={PROXY} />
</dd>
{#if choice === 'own'}
  <dt id="collection-proxy-protocol">{t('ui.settings.proxy_protocol')}</dt>
  <dd>
    <Segments labelledby="collection-proxy-protocol" items={PROTOCOLS} value={protocol as ProxyProtocol} onchange={(id) => id === protocol || set('protocol', id)} />
    {#if !PROTOCOLS.some(({ id }) => id === protocol)}<p class="note mono">{text(config.protocol)}</p>{/if}
  </dd>
  {@render field('hostname', 'ui.settings.proxy_host', config.hostname, (value) => edit((file) => writeAt(file, `${BASE}/hostname`, value)), { placeholder: t('ui.settings.proxy_host_example'), note: 'ui.settings.proxy_host_only' })}
  {@render field('port', 'ui.settings.proxy_port', config.port, (value) => set('port', /^\d+$/.test(value) ? Number(value) : value), { placeholder: text(USUAL_PORT[protocol as ProxyProtocol] ?? '') })}
  {@render field('auth/username', 'ui.settings.proxy_username', config.auth?.username, (value) => set('auth/username', value), { placeholder: t('ui.settings.proxy_optional'), note: 'ui.settings.proxy_method_text' })}
  {#if isOff}
    <dt></dt>
    <dd><p class="note">{t('ui.settings.proxy_account_off')}</p><Button onclick={() => edit((file) => writeAt(file, `${BASE}/auth/disabled`, undefined))}>{t('ui.settings.proxy_account_on')}</Button></dd>
  {/if}
  <AuthField {doc} base={BASE} name="auth/password" label={t('ui.settings.proxy_password')} value={text(config.auth?.password)} onchange={(value) => set('auth/password', value)} secret={{ name: 'proxy_password', place, isWanted: isOwn }} />
  {@render field('bypassProxy', 'ui.settings.proxy_bypass', config.bypassProxy, (value) => set('bypassProxy', value), { placeholder: t('ui.settings.proxy_bypass_example'), note: 'ui.settings.proxy_bypass_text' })}
{/if}
