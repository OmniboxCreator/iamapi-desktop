<script lang="ts">
  import AuthField from '../components/AuthField.svelte'
  import Button from '../components/Button.svelte'
  import Icon from '../components/Icon.svelte'
  import Issues from '../components/Issues.svelte'
  import Segments from '../components/Segments.svelte'
  import SecretValue from '../components/SecretValue.svelte'
  import type { Auth, OAuth1, OAuth2 } from '../lib/api'
  import { failureText, hasText, type Key, t } from '../lib/i18n.svelte'
  import { issuesAt, placeOf, readAt, writeAt } from '../lib/places'
  import { targetName } from '../lib/state/actions'
  import { openAuth, parentOfFile, tokenSubject } from '../lib/state/compose'
  import { useWorkspace } from '../lib/state/context'
  import type { OpenDocument } from '../lib/state/documents.svelte'
  import { fieldsOf } from '../lib/oauth'
  import { authKind } from '../lib/shape'
  import { onlyReference } from '../lib/template'
  import OAuthFields from './OAuthFields.svelte'
  import SigningOptions from './SigningOptions.svelte'
  import TokenBox from './TokenBox.svelte'

  let { doc }: { doc: OpenDocument } = $props()
  const ws = useWorkspace()
  const context = $derived(ws.contexts.of(doc.id))
  const field = $derived(placeOf(doc.kind, 'auth'))
  const written = () => (doc.misshapen ? undefined : (readAt(doc.value, field) as Auth | null | undefined))
  const auth = $derived<Auth>(written() ?? 'none')
  const type = $derived(authKind(auth))
  const applied = $derived(context.preview?.auth ?? null)
  /** En-tête que cette authentification ajoute, masqué. Une clé d'API choisit son nom ; un cookie du bocal n'en est pas une. */
  const header = $derived(
    context.preview?.headers.find(({ name, masked, origin }) => !origin && (name.toLowerCase() === 'authorization' || (applied?.kind === 'apikey' && masked && name.toLowerCase() !== 'cookie'))),
  )

  /** Rien au-dessus de la collection dont hériter. */
  const EDITABLE = $derived([...(doc.kind === 'collection' ? [] : ['inherit']), 'none', 'bearer', 'basic', 'apikey', 'oauth2', 'digest', 'ntlm', 'negotiate', 'wsse', 'awsv4', 'oauth1', 'akamai-edgegrid'])
  const nameOf = (kind: string) => (hasText(`ui.auth.${kind}`) ? t(`ui.auth.${kind}` as Key) : kind)
  const change = (next: Auth) => ws.documents.editValue(doc, (file) => writeAt(file, field, next))
  /** `name` : chemin dans l'authentification, `credentials/clientId`. */
  const set = (name: string, value: string) => change(writeAt(auth as object, `/${name}`, value) as Auth)
  /** Relue après l'attente du coffre : un autre type a pu être choisi, ou le fichier relu. */
  function current(kind: string) {
    const now = written()
    return now && typeof now === 'object' && authKind(now) === kind ? now : null
  }
  const placeIn = (kind: string) => (name: string) => (reference: string) => {
    const now = current(kind)
    if (now) change(writeAt(now, `/${name}`, reference))
    return now !== null
  }
  /** Figés à la création du champ : le type affiché ensuite n'est plus le sien, et sa valeur attendrait alors sans fin. */
  const wantedIn = (kind: string, isShown = (_: Auth) => true) => () => {
    const now = current(kind)
    return now !== null && isShown(now)
  }
  const text = (name: string) => String(readAt(auth, `/${name}`) ?? '')

  const NEW: Record<string, Auth> = {
    inherit: 'inherit',
    none: 'none',
    bearer: { type: 'bearer', token: '' },
    basic: { type: 'basic', username: '', password: '' },
    apikey: { type: 'apikey', key: '', value: '', placement: 'header' },
    oauth2: { type: 'oauth2', flow: 'client_credentials', accessTokenUrl: '', credentials: { clientId: '', clientSecret: '', placement: 'basic_auth_header' }, scope: '', tokenConfig: { placement: { header: 'Bearer' } } },
    digest: { type: 'digest', username: '', password: '' },
    ntlm: { type: 'ntlm', username: '', password: '' },
    negotiate: { type: 'ntlm', username: '', password: '', domain: 'negotiate:' },
    wsse: { type: 'wsse', username: '', password: '' },
    awsv4: { type: 'awsv4', accessKeyId: '', secretAccessKey: '', service: '', region: '' },
    oauth1: { type: 'oauth1', consumerKey: '', consumerSecret: '', accessToken: '', accessTokenSecret: '', signatureMethod: 'HMAC-SHA1', placement: 'header' },
    'akamai-edgegrid': { type: 'akamai-edgegrid', accessToken: '', clientToken: '', clientSecret: '' },
  }
  /** Champs des types simples ; `secret` : nom de la variable à créer. */
  const ACCOUNT: Array<{ name: string; label: Key; secret?: string }> = [{ name: 'username', label: 'ui.auth.username' }, { name: 'password', label: 'ui.auth.password', secret: 'password' }]
  const FIELDS: Record<string, Array<{ name: string; label: Key; secret?: string }>> = {
    bearer: [{ name: 'token', label: 'ui.auth.token', secret: 'token' }],
    basic: ACCOUNT,
    digest: ACCOUNT,
    ntlm: [...ACCOUNT, { name: 'domain', label: 'ui.auth.domain' }],
    negotiate: ACCOUNT,
    apikey: [{ name: 'key', label: 'ui.auth.key' }, { name: 'value', label: 'ui.auth.value', secret: 'api_key' }],
    wsse: ACCOUNT,
    awsv4: [
      { name: 'accessKeyId', label: 'ui.auth.access_key_id' },
      { name: 'secretAccessKey', label: 'ui.auth.secret_access_key', secret: 'aws_secret_access_key' },
      { name: 'sessionToken', label: 'ui.auth.session_token', secret: 'aws_session_token' },
      { name: 'service', label: 'ui.auth.service' },
      { name: 'region', label: 'ui.auth.region' },
      { name: 'profileName', label: 'ui.auth.profile_name' },
    ],
    oauth1: [
      { name: 'consumerKey', label: 'ui.auth.consumer_key' },
      { name: 'consumerSecret', label: 'ui.auth.consumer_secret', secret: 'consumer_secret' },
      { name: 'accessToken', label: 'ui.auth.access_token' },
      { name: 'accessTokenSecret', label: 'ui.auth.access_token_secret', secret: 'access_token_secret' },
      { name: 'callbackUrl', label: 'ui.auth.callback_url' },
      { name: 'verifier', label: 'ui.auth.verifier' },
      { name: 'realm', label: 'ui.auth.realm' },
      { name: 'version', label: 'ui.auth.version' },
      { name: 'timestamp', label: 'ui.auth.timestamp' },
      { name: 'nonce', label: 'ui.auth.nonce' },
    ],
    'akamai-edgegrid': [
      { name: 'accessToken', label: 'ui.auth.access_token', secret: 'akamai_access_token' },
      { name: 'clientToken', label: 'ui.auth.client_token', secret: 'akamai_client_token' },
      { name: 'clientSecret', label: 'ui.auth.client_secret', secret: 'akamai_client_secret' },
      { name: 'baseURL', label: 'ui.auth.base_url' },
      { name: 'headersToSign', label: 'ui.auth.headers_to_sign' },
      { name: 'nonce', label: 'ui.auth.nonce' },
      { name: 'timestamp', label: 'ui.auth.timestamp' },
    ],
  }
  const fields = $derived(Object.hasOwn(FIELDS, type) ? FIELDS[type]! : [])
  /** Champs déjà remplis, par type, tant que l'onglet est ouvert. Une valeur qui attend le coffre n'y est jamais. */
  const kept = () => (ws.kept.get(`${doc.id} auths`) ?? {}) as Record<string, Auth>
  function chooseKind(id: string) {
    if (id === type) return
    const next = kept()[id] ?? NEW[id]!
    ws.kept.set(`${doc.id} auths`, { ...kept(), [type]: auth })
    change(next)
  }
  function showKinds(event: MouseEvent) {
    ws.popups.open({
      anchor: event.currentTarget as HTMLElement,
      label: t('ui.auth.kind'),
      // Un type que ce menu ne sait pas créer, Digest par exemple, se retrouve aussi.
      items: [...new Set([...EDITABLE, type, ...Object.keys(kept())])].map((id) => ({ id, label: nameOf(id), checked: id === type })),
      pick: chooseKind,
    })
  }
  /** D'où vient l'authentification, dit d'une phrase : un dossier la transmet, une requête l'emploie. */
  const origin = $derived.by(() => {
    if (doc.kind !== 'request') return type === 'inherit' ? t('ui.auth.passed_through') : type === 'none' ? t('ui.auth.stops_here') : t('ui.auth.given')
    if (type !== 'inherit') return t('ui.auth.own')
    // Sans aperçu, rien ne dit encore d'où elle vient, ni qu'aucun niveau n'en définit.
    if (!context.preview) return t('ui.auth.inherits')
    return applied ? t('ui.auth.inherited_from', { place: targetName(ws, applied.origin.path) }) : t('ui.auth.inherits_nothing')
  })
  /** Refus du cœur qui vise l'authentification entière : type pas encore pris en charge, ici ou au niveau qui la transmet. */
  const isMissing = $derived(context.failure?.code === 'signatures.missing')
  const refused = $derived(context.failure && /^(request\.auth_unsupported|signatures\.)/.test(context.failure.code) && !isMissing ? context.failure : null)
  /** Champ que la signature réclame, montré à sa ligne. */
  const missing = (name: string) => (isMissing && context.failure!.params.field === name ? { ...context.failure!, field: `${field}/${name}` } : null)

  /** Dernière demande de jeton refusée, tant que ni la configuration ni l'environnement n'ont changé. */
  const request = $derived(ws.tokens.of(doc.id))
  const failure = $derived(request.subject === tokenSubject(ws, doc) ? request.failure : null)
  const isAtField = $derived(type === 'oauth2' && fieldsOf(auth as OAuth2).some((name) => failure?.field === `${field}/${name}`))
  const isOAuth = $derived(type === 'oauth2' || (type === 'inherit' && applied?.kind === 'oauth2'))
  const isManual = $derived(type === 'oauth2' && (auth as OAuth2).settings?.autoFetchToken === false)

  const others = $derived(issuesAt(doc.issues, field).filter((issue) => !fields.some(({ name }) => issue.field === `${field}/${name}`) && issue.field !== `${field}/placement`))
  const secretName = $derived(text(fields.find(({ secret }) => secret)?.name ?? ''))
  const variable = $derived(context.variables?.get(onlyReference(secretName) ?? '') ?? null)
</script>

<div class="tools">
  <span>{origin}</span>
</div>
<div class="scroll">
  <dl>
    <dt>{t('ui.auth.kind')}</dt>
    <dd>
      <span class="choice"><Button aria-haspopup="menu" onclick={showKinds}><span class="sr">{t('ui.auth.kind')}</span>{nameOf(type)}<Icon name="down" /></Button></span>
      {#if refused}
        <p class="note bad"><Icon name="alert" /><span>{failureText(refused)}</span></p>
        {#if refused.params.path}<p class="open"><Button onclick={() => openAuth(ws, doc, parentOfFile(refused.params.path!))}>{t('ui.advice.auth_source_do')}</Button></p>{/if}
      {/if}
      <Issues issues={others} place={field} />
      {#if type === 'ntlm' || type === 'negotiate'}<p class="read">{t(`ui.auth.session_${type}`)}</p>{/if}
    </dd>
    {#if type === 'inherit' && applied}
      <dt>{t('ui.auth.applied')}</dt>
      <dd class="applied"><span>{nameOf(applied.kind)}</span>{#if applied.origin.path !== null}<Button variant="quiet" icon="edit" onclick={() => openAuth(ws, doc, applied.origin.path!)}>{t('ui.auth.open', { place: targetName(ws, applied.origin.path) })}</Button>{/if}</dd>
    {/if}
    {#if isOAuth}
      <dt>{t('ui.auth.token')}</dt>
      <dd><TokenBox {doc} {failure} {isAtField} {isManual} /></dd>
    {/if}
    {#if type === 'oauth2'}
      <OAuthFields {doc} auth={auth as OAuth2} {field} {failure} onchange={change} place={placeIn('oauth2')} isWanted={(name) => wantedIn('oauth2', (now) => fieldsOf(now as OAuth2).includes(name))} />
    {:else if type !== 'inherit' && !EDITABLE.includes(type)}
      <dt></dt>
      <dd class="read">{t('ui.auth.read_only')}</dd>
    {/if}
    {#each fields as { name, label, secret } (`${type} ${name}`)}
      <AuthField {doc} base={field} {name} label={t(label)} value={text(name)} onchange={(value) => set(name, value)} secret={secret ? { name: secret, place: placeIn(type)(name), isWanted: wantedIn(type) } : undefined} failure={missing(name)} />
    {/each}
    {#if type === 'oauth1'}
      <SigningOptions auth={auth as OAuth1} {field} issues={doc.issues} missingKey={missing('privateKey') !== null} onchange={change} />
    {/if}
    {#if type === 'apikey'}
      <dt id="auth-placement">{t('ui.auth.placement')}</dt>
      <dd>
        <Segments labelledby="auth-placement" items={[{ id: 'header', label: t('ui.auth.in_header') }, { id: 'query', label: t('ui.auth.in_address') }]} value={text('placement') === 'query' ? 'query' : 'header'} onchange={(id) => set('placement', id)} />
        <Issues issues={issuesAt(doc.issues, `${field}/placement`)} place={field} />
      </dd>
    {/if}
    {#if variable}
      <dt>{t('ui.auth.current')}</dt>
      <dd>{#key `${variable.origin.path} ${variable.name}`}<SecretValue {doc} {variable} />{/key}</dd>
    {/if}
    {#if type === 'oauth1' && text('placement') !== 'header' && text('placement') !== ''}<dt></dt><dd class="read">{t('ui.auth.added_at_send')}</dd>{/if}
    {#if header}
      <dt>{t('ui.auth.header')}</dt>
      <dd class="mono">{header.name}: {header.value}</dd>
    {/if}
  </dl>
</div>

<style>
  /* Les lignes d'OAuth 2.0 viennent d'autres composants, dans la même grille. */
  dl { display: grid; grid-template-columns: 130px minmax(0, 460px); gap: var(--s4); padding: var(--s4) 14px var(--s6); line-height: 30px }
  dl :global(dt) { padding-top: 6px; color: var(--text2); line-height: 1.4 }
  dl :global(dd) { min-width: 0; overflow-wrap: anywhere }
  .read { line-height: 1.4; color: var(--text2) }
  .note { line-height: 1.4 }
  .open { margin-top: 6px; line-height: 1 }
  .applied { display: flex; flex-wrap: wrap; align-items: center; gap: 0 var(--s3) }
  dl :global(.choice button) { height: 30px }
  @container (max-width: 400px) { dl { grid-template-columns: minmax(0, 1fr); gap: 0 } dl :global(dd) { margin-bottom: var(--s3) } }
</style>
