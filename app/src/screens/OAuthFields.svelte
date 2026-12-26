<script lang="ts">
  import AuthField from '../components/AuthField.svelte'
  import Button from '../components/Button.svelte'
  import Icon from '../components/Icon.svelte'
  import Segments from '../components/Segments.svelte'
  import type { Failure, OAuth2 } from '../lib/api'
  import { hasText, type Key, t } from '../lib/i18n.svelte'
  import { fieldsOf, type Flow, FLOWS, others, type Pkce, pkceOf, tokenPlace, withFlow, withPkce, withTokenPlace } from '../lib/oauth'
  import { readAt, writeAt } from '../lib/places'
  import { useWorkspace } from '../lib/state/context'
  import type { OpenDocument } from '../lib/state/documents.svelte'

  type Props = {
    doc: OpenDocument
    auth: OAuth2
    /** Pointeur de l'authentification dans le document. */
    field: string
    failure: Failure | null
    onchange: (auth: OAuth2) => void
    /** Écrit la référence d'une valeur mise au coffre, si l'authentification est toujours celle-ci. */
    place: (name: string) => (reference: string) => boolean
    /** Le parcours choisi emploie-t-il encore ce champ ? Sinon, la valeur qui attend le coffre est abandonnée. */
    isWanted: (name: string) => () => boolean
  }
  let { doc, auth, field, failure, onchange, place, isWanted }: Props = $props()
  const ws = useWorkspace()

  const LABELS: Record<string, { label: Key; note?: Key; placeholder?: string; secret?: string }> = {
    authorizationUrl: { label: 'ui.oauth.authorization_url' },
    accessTokenUrl: { label: 'ui.oauth.token_url' },
    callbackUrl: { label: 'ui.oauth.callback_url', note: 'ui.oauth.callback_text', placeholder: 'http://127.0.0.1/callback' },
    'credentials/clientId': { label: 'ui.oauth.client_id' },
    'credentials/clientSecret': { label: 'ui.oauth.client_secret', secret: 'client_secret' },
    'resourceOwner/username': { label: 'ui.auth.username' },
    'resourceOwner/password': { label: 'ui.auth.password', secret: 'password' },
    scope: { label: 'ui.oauth.scope', note: 'ui.oauth.scope_text' },
    state: { label: 'ui.oauth.state', note: 'ui.oauth.state_text' },
  }
  const flowName = (flow: string) => (hasText(`ui.oauth.flow.${flow}`) ? t(`ui.oauth.flow.${flow}` as Key) : flow)
  const flowLabel = $derived(auth.flow ? flowName(auth.flow) : t('ui.oauth.no_flow'))
  const inBody = $derived(auth.credentials?.placement !== 'basic_auth_header')
  const pkce = $derived(pkceOf(auth))
  const token = $derived(tokenPlace(auth))
  const kept = $derived(others(auth))

  function showFlows(event: MouseEvent) {
    ws.popups.open({
      anchor: event.currentTarget as HTMLElement,
      label: t('ui.oauth.flow'),
      items: FLOWS.map((flow) => ({ id: flow, label: flowName(flow), checked: flow === auth.flow })),
      pick: (flow) => onchange(withFlow(auth, flow as Flow)),
    })
  }
</script>

<dt>{t('ui.oauth.flow')}</dt>
<dd>
  <span class="choice"><Button aria-haspopup="menu" onclick={showFlows}><span class="sr">{t('ui.oauth.flow')}</span>{flowLabel}<Icon name="down" /></Button></span>
  {#if auth.flow && hasText(`ui.oauth.about.${auth.flow}`)}<p class="note">{t(`ui.oauth.about.${auth.flow}` as Key)}</p>{/if}
</dd>
{#each fieldsOf(auth) as name (name)}
  {#if name === 'credentials/placement'}
    <dt id="oauth-placement">{t('ui.oauth.placement')}</dt>
    <dd><Segments labelledby="oauth-placement" items={[{ id: 'basic_auth_header', label: t('ui.oauth.basic') }, { id: 'body', label: t('ui.request.body') }]} value={inBody ? 'body' : 'basic_auth_header'} onchange={(id) => onchange(writeAt(auth, '/credentials/placement', id))} /></dd>
  {:else if name === 'pkce'}
    <dt id="oauth-pkce">{t('ui.oauth.pkce')}</dt>
    <dd>
      <Segments labelledby="oauth-pkce" items={(['S256', 'plain', 'off'] satisfies Array<Pkce>).map((id) => ({ id, label: id === 'off' ? t('ui.oauth.pkce_off') : id }))} value={pkce} onchange={(id) => onchange(withPkce(auth, id))} />
      {#if pkce !== 'S256'}<p class="note warning"><Icon name="alert" /><span>{t(pkce === 'off' ? 'ui.oauth.pkce_off_text' : 'ui.oauth.pkce_plain_text')}</span></p>{/if}
    </dd>
  {:else}
    {const { label, note, placeholder, secret } = $derived(LABELS[name]!)}
    <AuthField
      {doc}
      base={field}
      {name}
      label={t(label)}
      value={String(readAt(auth, `/${name}`) ?? '')}
      {placeholder}
      note={note && t(note)}
      {failure}
      secret={secret ? { name: secret, place: place(name), isWanted: isWanted(name) } : undefined}
      onchange={(text) => onchange(writeAt(auth, `/${name}`, text))}
    />
  {/if}
{/each}
{#if auth.flow}
  <dt id="oauth-token">{t('ui.oauth.token_place')}</dt>
  <dd><Segments labelledby="oauth-token" items={[{ id: 'header', label: t('ui.auth.in_header') }, { id: 'query', label: t('ui.auth.in_address') }]} value={token.kind} onchange={(id) => id === token.kind || onchange(withTokenPlace(auth, id, id === 'header' ? 'Bearer' : 'access_token'))} /></dd>
  <AuthField {doc} base={field} name="tokenConfig/placement/{token.kind}" label={t(token.kind === 'header' ? 'ui.oauth.prefix' : 'ui.oauth.parameter')} value={token.text} placeholder={token.kind === 'header' ? t('ui.body.type_none') : 'access_token'} onchange={(text) => onchange(withTokenPlace(auth, token.kind, text))} />
{/if}
{#if kept.length}
  <dt></dt>
  <dd class="kept">{t('ui.oauth.others')} <span class="mono">{kept.join(', ')}</span></dd>
{/if}

<style>
  .kept { line-height: 1.4; color: var(--text2) }
  .note { margin-top: 4px; line-height: 1.4 }
  .warning { color: var(--text) }
  .warning :global(svg) { color: var(--warn) }
</style>
