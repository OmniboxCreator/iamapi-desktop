<script lang="ts">
  import Button from '../components/Button.svelte'
  import type { RequestFile } from '../lib/api'
  import { advice, headline, isUnsent, phaseName, type Remedy, split, stages } from '../lib/exchange'
  import { dateTime, duration, failureText, type Key, t } from '../lib/i18n.svelte'
  import { copy, send, targetName } from '../lib/state/actions'
  import { allowFile, allowProxy, askToken, openAuth, openCollectionSettings, parentOfFile } from '../lib/state/compose'
  import { useWorkspace } from '../lib/state/context'
  import { showCookies, showProxy, showSettings } from '../lib/state/sheets'
  import type { OpenDocument } from '../lib/state/documents.svelte'
  import type { Broken } from '../lib/state/sends.svelte'
  import { requestFile } from '../lib/state/workspace.svelte'
  import { schemeOwner } from '../lib/template'

  let { doc, broken }: { doc: OpenDocument; broken: Broken } = $props()
  const ws = useWorkspace()
  const { failure, steps, address, at } = $derived(broken)
  const steer = $derived(advice(failure, ws.contexts.of(doc.id).preview?.proxy?.fromCollection))
  const text = $derived(failureText(failure))
  /** Première phrase en titre, le reste dessous. */
  const dated = $derived(headline(failure, at))
  const [title, rest] = $derived(dated ? [dated.title, ''] : split(text))
  const isCertificate = $derived(failure.code.startsWith('net.tls_'))

  function setScheme(scheme: string) {
    ws.documents.editValue<RequestFile>(doc, (file) => ({ ...file, http: { ...file.http, url: String(file.http?.url ?? '').replace(/^(\w+:\/\/)?/, scheme) } }))
    void send(ws)
  }
  /** « Envoyer en http:// » n'a de sens que si l'adresse écrite porte elle-même son schéma. */
  const owner = $derived.by(() => {
    const variables = ws.contexts.of(doc.id).variables
    const name = schemeOwner(String(requestFile(doc).http?.url ?? ''), (wanted) => variables?.get(wanted)?.value)
    return name ? { name, place: targetName(ws, variables?.get(name)?.origin.path ?? null) } : null
  })
  const isScheme = (remedy: Remedy | null) => remedy === 'http' || remedy === 'https'
  const details = $derived([text, ...Object.entries(failure.params).map(([name, value]) => `${name}: ${value}`), failure.code, dateTime(at)].join('\n'))
  const REMEDIES: Record<Remedy, { label: Key; run: () => unknown }> = {
    copy: { label: 'ui.advice.copy', run: () => copy(ws, details, t('ui.advice.copied')) },
    retry: { label: 'ui.action.retry', run: () => send(ws) },
    insecure: { label: 'ui.advice.insecure_do', run: () => send(ws, { insecure: true }) },
    http: { label: 'ui.advice.http_do', run: () => setScheme('http://') },
    https: { label: 'ui.advice.https_do', run: () => setScheme('https://') },
    token: { label: 'ui.advice.token', run: () => askToken(ws, doc) },
    auth: { label: 'ui.advice.oauth_do', run: () => (ws.requestTab = 'auth') },
    source: { label: 'ui.advice.auth_source_do', run: () => openAuth(ws, doc, parentOfFile(failure.params.path ?? '')) },
    file: { label: 'ui.advice.allow_do', run: async () => (await allowFile(ws, doc)) && send(ws, {}, doc) },
    body: { label: 'ui.advice.file_do', run: () => (ws.requestTab = 'body') },
    headers: { label: 'ui.advice.cookie_header_do', run: () => (ws.requestTab = 'headers') },
    cookies: { label: 'ui.advice.cookies_do', run: () => showCookies(ws, doc, failure.params.host ?? address) },
    settings: { label: 'ui.advice.proxy_settings_do', run: () => showProxy(ws, failure.code) },
    certificates: { label: 'ui.advice.certificates_do', run: () => showSettings(ws, 'certificates') },
    collection: { label: 'ui.advice.collection_do', run: () => openCollectionSettings(ws, doc) },
    proxy: { label: 'ui.advice.allow_do', run: async () => (await allowProxy(ws, doc)) && send(ws, {}, doc) },
  }
</script>

<div class="scroll">
  <div>
    <h2>{title}</h2>
    {#if rest}<p>{rest}</p>{/if}
    {#if steps.length}<p>{isUnsent(steps) ? t('ui.failure.nothing_left') : t('ui.failure.may_have_left')}</p>{/if}
  </div>
  {#if steps.length}
    <ol class="stages" aria-label={t('ui.failure.stages')}>
      {#each stages(steps) as stage, i (i)}
        <li class={stage.state}><b>{phaseName(stage.phase)}</b>{stage.ms !== null ? duration(stage.ms) : t(stage.state === 'broken' ? (isCertificate ? 'ui.failure.refused' : 'ui.failure.stopped') : 'ui.failure.not_started')}</li>
      {/each}
    </ol>
  {/if}
  {#if isCertificate}
    <dl>
      {#each dated?.facts ?? [] as [name, value] (name)}<dt>{name}</dt><dd>{value}</dd>{/each}
      <dt>{t('ui.failure.clock')}</dt><dd>{dateTime(at)}</dd>
    </dl>
  {/if}
  {#if steer.length}
    <div>
      <h3>{t('ui.advice.title')}</h3>
      <ol class="advice">
        {#each steer as entry, i (entry.title)}
          <li>
            <span aria-hidden="true">{i + 1}</span><b>{t(entry.title)}</b>
            {#if owner && isScheme(entry.remedy)}
              <p>{t(entry.text)} {t('ui.advice.scheme_owner', { name: `{{${owner.name}}}`, place: owner.place })}</p>
              <Button onclick={() => (ws.requestTab = 'variables')}>{t('ui.advice.scheme_owner_do')}</Button>
            {:else}
              <p>{t(entry.text)}</p>
              {#if entry.remedy}<Button icon={entry.remedy === 'copy' ? 'copy' : undefined} onclick={REMEDIES[entry.remedy].run}>{t(REMEDIES[entry.remedy].label)}</Button>{/if}
            {/if}
          </li>
        {/each}
      </ol>
    </div>
  {:else}
    <p><Button shortcut="send" onclick={() => send(ws)}>{t('ui.action.retry')}</Button></p>
  {/if}
</div>

<style>
  .scroll { padding: var(--s5) 18px var(--s6); display: grid; align-content: start; gap: var(--s5) }
  .scroll > * { max-width: 680px }
  h2 { font-size: var(--t5); line-height: 1.25; text-wrap: balance; overflow-wrap: anywhere }
  h2 + p { margin-top: 6px }
  h3 { font-size: var(--t3); margin-bottom: var(--s3) }
  /* Une empreinte SHA-256 n'a aucun blanc : sans cela, elle pousse les boutons hors du volet. */
  p { color: var(--text2); overflow-wrap: anywhere }
  dl { display: grid; grid-template-columns: max-content 1fr; gap: 4px var(--s5) }
  dt { color: var(--text3) }
  .stages { display: flex; gap: 2px }
  .stages li { flex: 1; min-width: 0; padding-top: 7px; border-top: 4px solid var(--network); font-size: var(--t2); color: var(--text2) }
  .stages b { display: block; color: var(--text) }
  .stages .broken { flex: 1.5; border-top-color: var(--bad) }
  .stages .broken, .stages .broken b { color: var(--bad) }
  .stages .pending { border-top: 4px dotted var(--edge-strong) }
  .stages .pending b { color: var(--text2) }
  .advice li { display: grid; grid-template-columns: 22px 1fr auto; gap: 2px var(--s3); padding: 10px 0; border-top: 1px solid var(--rule); align-items: center }
  .advice span { grid-row: 1 / 3; align-self: start; font: 600 var(--t3)/1.4 var(--mono); color: var(--text3) }
  .advice b { font-weight: 600 }
  .advice p { grid-column: 2 }
  .advice :global(button) { grid-column: 3; grid-row: 1 / 3 }
  @container (max-width: 500px) {
    .advice :global(button) { grid-column: 2; grid-row: auto; justify-self: start; margin-top: 6px }
    .advice span { grid-row: 1 / 4 }
  }
</style>
