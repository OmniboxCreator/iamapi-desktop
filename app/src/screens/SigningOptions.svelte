<script lang="ts">
  import Issues from '../components/Issues.svelte'
  import Segments from '../components/Segments.svelte'
  import type { Auth, Failure, OAuth1 } from '../lib/api'
  import { t } from '../lib/i18n.svelte'
  import { issuesAt } from '../lib/places'

  type Props = { auth: OAuth1; field: string; issues: Array<Failure>; missingKey: boolean; onchange: (next: Auth) => void }
  /** Choix d'OAuth 1.0 : méthode, emplacement, et la clé privée des méthodes RSA. */
  let { auth, field, issues, missingKey, onchange }: Props = $props()
  const METHODS = ['HMAC-SHA1', 'HMAC-SHA256', 'HMAC-SHA512', 'RSA-SHA1', 'RSA-SHA256', 'RSA-SHA512', 'PLAINTEXT'] as const
  const method = $derived(auth.signatureMethod ?? 'HMAC-SHA1')
  const key = $derived(auth.privateKey ?? { type: 'file' as const, value: '' })
  const set = (change: Partial<OAuth1>) => onchange({ ...auth, ...change })
</script>

<dt><label for="signature-method">{t('ui.auth.signature_method')}</label></dt>
<dd>
  <select id="signature-method" value={method} onchange={(event) => set({ signatureMethod: event.currentTarget.value as OAuth1['signatureMethod'] })}>
    {#each METHODS as one (one)}<option value={one}>{one}</option>{/each}
  </select>
  <Issues issues={issuesAt(issues, `${field}/signatureMethod`)} place={field} />
</dd>
{#if method.startsWith('RSA')}
  <dt id="key-kind">{t('ui.auth.private_key')}</dt>
  <dd>
    <Segments labelledby="key-kind" items={[{ id: 'file', label: t('ui.auth.key_file') }, { id: 'text', label: t('ui.auth.key_text') }]} value={key.type ?? 'text'} onchange={(type) => set({ privateKey: { ...key, type } })} />
    {#if key.type === 'file'}
      <input class="mono" aria-labelledby="key-kind" autocomplete="off" spellcheck="false" value={String(key.value)} oninput={(event) => set({ privateKey: { ...key, value: event.currentTarget.value } })} />
    {:else}
      <textarea class="mono" aria-labelledby="key-kind" autocomplete="off" spellcheck="false" rows="4" placeholder={'{{private_key}}'} value={String(key.value)} oninput={(event) => set({ privateKey: { ...key, value: event.currentTarget.value } })}></textarea>
    {/if}
    {#if missingKey}<p class="note bad" role="alert">{t('ui.auth.private_key_missing')}</p>{/if}
  </dd>
{/if}
<dt id="oauth1-placement">{t('ui.auth.placement')}</dt>
<dd>
  <Segments labelledby="oauth1-placement" items={[{ id: 'header', label: t('ui.auth.in_header') }, { id: 'query', label: t('ui.auth.in_address') }, { id: 'body', label: t('ui.auth.in_body') }]} value={auth.placement ?? 'header'} onchange={(placement) => set({ placement })} />
</dd>
<dt id="body-hash">{t('ui.auth.body_hash')}</dt>
<dd>
  <Segments labelledby="body-hash" items={[{ id: 'yes', label: t('ui.settings.yes') }, { id: 'no', label: t('ui.settings.no') }]} value={auth.includeBodyHash ? 'yes' : 'no'} onchange={(id) => set({ includeBodyHash: id === 'yes' })} />
</dd>

<style>
  input, textarea, select { width: 100%; margin-top: var(--s2) }
  select { margin-top: 0 }
</style>
