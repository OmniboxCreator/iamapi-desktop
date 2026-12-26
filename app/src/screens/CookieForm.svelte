<script lang="ts">
  import { untrack } from 'svelte'
  import Button from '../components/Button.svelte'
  import Icon from '../components/Icon.svelte'
  import Segments from '../components/Segments.svelte'
  import type { CollectionId, Cookie, SameSite } from '../lib/api'
  import { failureOf } from '../lib/api/failure'
  import { cookieId, type Draft, expiryText, FIELD_OF, readExpiry, toDraft, toExpiry } from '../lib/cookies'
  import { hostOf } from '../lib/exchange'
  import { failureText, t } from '../lib/i18n.svelte'
  import { useWorkspace } from '../lib/state/context'

  type Props = { jar: CollectionId | null; cookie: Cookie | null; site: string; onback: (saved: string, jar: CollectionId | null) => unknown }
  let props: Props = $props()
  const { jar, cookie, site, onback } = untrack(() => props)
  const ws = useWorkspace()
  /** Un nouveau cookie vise le site filtré, sinon celui de la requête affichée. */
  function blank(): Draft {
    const address = ws.doc ? (ws.contexts.of(ws.doc.id).preview?.address ?? '') : ''
    const own = hostOf(address).replace(/:\d+$/, '')
    return { name: '', domain: /^[^\s/]+\.[^\s/]+$/.test(site) ? site : own, hostOnly: true, path: '/', expiry: '', secure: address.startsWith('https:'), httpOnly: false, sameSite: null }
  }
  let draft = $state(cookie ? toDraft(cookie) : blank())
  let refusal = $state.raw<{ field: keyof Draft | 'value' | null; text: string } | null>(null)
  let isVisible = $state(false)
  let isSaving = false
  let value: HTMLInputElement
  let body: HTMLElement | undefined = $state()
  /** Date pas encore finie de taper : rien à en dire. */
  const expiry = $derived(readExpiry(draft.expiry))
  const wrong = (field: keyof Draft | 'value') => refusal?.field === field || undefined

  function refuse(field: keyof Draft | 'value' | null, text: string) {
    refusal = { field, text }
    requestAnimationFrame(() => body?.querySelector<HTMLElement>('[aria-invalid=true]')?.focus())
  }

  export async function submit() {
    if (isSaving) return
    const expiresAt = cookie && draft.expiry === toExpiry(cookie.expiresAt) ? cookie.expiresAt : readExpiry(draft.expiry)
    if (Number.isNaN(expiresAt)) return refuse('expiry', t('ui.cookies.bad_date'))
    if (expiresAt !== null && expiresAt <= Date.now()) return refuse('expiry', t('ui.cookies.past_date'))
    const { hostOnly, secure, httpOnly, sameSite } = draft
    const key = { domain: `${hostOnly ? '' : '.'}${draft.domain.trim().toLowerCase()}`, path: draft.path.trim(), name: draft.name.trim() }
    isSaving = true
    try {
      // Vide, la valeur d'un cookie connu reste celle qu'il a.
      await ws.api.cookieSave({ collection: jar, cookie: { key, value: value.value || (cookie ? null : ''), expiresAt, hostOnly, secure, httpOnly, sameSite }, replaces: cookie?.key ?? null })
      ws.say('ui.cookies.saved', { name: key.name })
      await onback(cookieId(key), jar)
    } catch (reason) {
      const failure = failureOf(reason)
      if (!ws.sheet) ws.dialogs.fail(failureText(failure))
      else refuse(FIELD_OF[failure.code] ?? null, failureText(failure))
    } finally {
      isSaving = false
    }
  }
</script>

{#snippet trouble(field: keyof Draft | 'value')}{#if refusal?.field === field}<p class="note bad" id="cookie-{field}-note" role="alert"><Icon name="alert" small /><span>{refusal.text}</span></p>{/if}{/snippet}

{#snippet text(field: 'name' | 'domain' | 'path')}
  <span class="box"><input id="cookie-{field}" class="mono" data-first={field === 'name' && !cookie ? '' : undefined} autocomplete="off" spellcheck="false" bind:value={draft[field]} aria-invalid={wrong(field)} aria-describedby="cookie-{field}-note" /></span>
  {@render trouble(field)}
{/snippet}

<div class="form" bind:this={body} {@attach (node) => node.querySelector<HTMLElement>(cookie ? '#cookie-value' : '#cookie-name')?.focus()}>
  {#if refusal && !refusal.field}<p class="note bad" role="alert">{refusal.text}</p>{/if}
  <dl class="settings">
    <dt><label for="cookie-name">{t('ui.table.name')}</label></dt>
    <dd>{@render text('name')}</dd>
    <dt><label for="cookie-value">{t('ui.table.value')}</label></dt>
    <dd>
      <span class="box">
        <input id="cookie-value" bind:this={value} class="mono" type={isVisible ? 'text' : 'password'} autocomplete="off" spellcheck="false" placeholder={cookie ? t('ui.cookies.unchanged') : undefined} aria-invalid={wrong('value')} aria-describedby="cookie-value-note" />
        <Button variant="icon" icon="eye" label={t('ui.cookies.show_typed')} aria-pressed={isVisible} onclick={() => (isVisible = !isVisible)} />
      </span>
      {@render trouble('value')}
    </dd>
    <dt><label for="cookie-domain">{t('ui.cookies.domain')}</label></dt>
    <dd>
      {@render text('domain')}
      <label class="check"><input type="checkbox" bind:checked={draft.hostOnly} />{t('ui.cookies.host_only')}</label>
      <p class="note under">{t('ui.cookies.host_only_text')}</p>
    </dd>
    <dt><label for="cookie-path">{t('ui.cookies.path')}</label></dt>
    <dd>{@render text('path')}</dd>
    <dt><label for="cookie-expiry">{t('ui.cookies.expires')}</label></dt>
    <dd>
      <span class="line"><span class="box date"><input id="cookie-expiry" class="mono" autocomplete="off" spellcheck="false" bind:value={draft.expiry} aria-invalid={wrong('expiry')} aria-describedby="cookie-expiry-note" /></span>{#if expiry === null || expiry > Date.now()}<span class="unit">{expiryText(expiry, Date.now())}</span>{/if}</span>
      {#if refusal?.field === 'expiry'}{@render trouble('expiry')}{:else}<p class="note" id="cookie-expiry-note">{t('ui.cookies.expiry_text')}</p>{/if}
    </dd>
    <dt>{t('ui.cookies.attributes')}</dt>
    <dd>
      <label class="check"><input type="checkbox" bind:checked={draft.secure} /><span class="mono">Secure</span><span class="unit">{t('ui.cookies.secure_text')}</span></label>
      <label class="check"><input type="checkbox" bind:checked={draft.httpOnly} /><span class="mono">HttpOnly</span><span class="unit">{t('ui.cookies.http_only_text')}</span></label>
    </dd>
    <dt id="cookie-same-site" class="mono">SameSite</dt>
    <dd>
      <Segments labelledby="cookie-same-site" items={[{ id: '', label: t('ui.cookies.unspecified') }, { id: 'strict', label: 'Strict' }, { id: 'lax', label: 'Lax' }, { id: 'none', label: 'None' }]} value={draft.sameSite ?? ''} onchange={(id) => (draft.sameSite = (id || null) as SameSite | null)} />
      {@render trouble('sameSite')}
      <p class="note">{t('ui.cookies.same_site_text')}</p>
    </dd>
  </dl>
</div>

<style>
  .form { flex: 1; min-height: 0; margin: 0 calc(-1 * var(--s5)); padding: var(--s4) var(--s5) var(--s6); overflow: auto; background: var(--bg2); border-block: 1px solid var(--rule); container-type: inline-size }
  .settings .line .date { width: 180px }
  .check { display: flex; flex-wrap: wrap; align-items: center; gap: 2px var(--s3); min-height: 30px; cursor: pointer }
  .settings .under { margin: -2px 0 0 24px }
</style>
