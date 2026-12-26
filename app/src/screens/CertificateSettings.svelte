<script lang="ts">
  import Button from '../components/Button.svelte'
  import Icon from '../components/Icon.svelte'
  import Segments from '../components/Segments.svelte'
  import { type Key, t } from '../lib/i18n.svelte'
  import { type Field, type Form, isIncomplete } from '../lib/settings'
  import { useWorkspace } from '../lib/state/context'

  let { form = $bindable(), problems }: { form: Form; problems: Partial<Record<Field, Key>> } = $props()
  const ws = useWorkspace()
  const inputs: Record<string, HTMLInputElement | null> = {}

  /** Lues au moment d'enregistrer, jamais gardées ailleurs que dans leur champ. Vide : rien à changer. */
  export const passphrases = () => Object.fromEntries(Object.entries(inputs).map(([id, input]) => [id, input?.value || null]))

  async function pick(write: (path: string) => void) {
    const picked = await ws.attempt(ws.api.certificatePick())
    if (picked) write(picked)
  }
  function add() {
    form.certificates.push({ id: crypto.randomUUID(), domain: '', kind: 'pem', certificatePath: '', keyPath: '', hasPassphrase: false, passphrase: null, disabled: false })
  }
</script>

{#snippet file(id: string, value: string, label: Key, write: (path: string) => void)}
  <dt id="{id}-label">{t(label)}</dt>
  <dd>
    <span class="line">
      <span class="box wide"><input {id} class="mono" autocomplete="off" spellcheck="false" aria-labelledby="{id}-label" {value} oninput={(event) => write(event.currentTarget.value)} /></span>
      <Button aria-describedby="{id}-label" onclick={() => pick(write)}>{t('ui.settings.certificate_choose')}</Button>
    </span>
  </dd>
{/snippet}

<p class="lead">{t('ui.settings.certificates_text')}</p>
<dl class="settings">
  {@render file('authority', form.authority?.path ?? '', 'ui.settings.authority', (path) => (form.authority = path ? { path, replacesSystem: form.authority?.replacesSystem ?? false } : null))}
  <dt></dt>
  <dd>
    {#if form.authority}
      <Segments labelledby="authority-label" items={[{ id: 'add', label: t('ui.settings.authority_add') }, { id: 'replace', label: t('ui.settings.authority_replace') }]} value={form.authority.replacesSystem ? 'replace' : 'add'} onchange={(id) => form.authority && (form.authority.replacesSystem = id === 'replace')} />
    {/if}
    <p class="note">{t('ui.settings.authority_text')}</p>
  </dd>
</dl>

{#each form.certificates as one, rank (one.id)}
  <fieldset>
    <legend>{t('ui.settings.certificate_of', { domain: one.domain || String(rank + 1) })}</legend>
    <dl class="settings">
      <dt><label for="domain-{one.id}">{t('ui.settings.certificate_domain')}</label></dt>
      <dd><span class="box"><input id="domain-{one.id}" class="mono" autocomplete="off" spellcheck="false" placeholder={t('ui.settings.certificate_domain_example')} bind:value={one.domain} aria-invalid={(problems.certificates && !one.domain.trim()) || undefined} /></span></dd>
      <dt id="kind-{one.id}">{t('ui.settings.certificate_kind')}</dt>
      <dd><Segments labelledby="kind-{one.id}" items={[{ id: 'pem', label: 'PEM' }, { id: 'pkcs12', label: 'PFX (PKCS #12)' }]} value={one.kind} onchange={(kind) => (one.kind = kind)} /></dd>
      {@render file(`certificate-${one.id}`, one.certificatePath, 'ui.settings.certificate_file', (path) => (one.certificatePath = path))}
      {#if one.kind === 'pem'}{@render file(`key-${one.id}`, one.keyPath, 'ui.settings.certificate_key', (path) => (one.keyPath = path))}{/if}
      <dt><label for="passphrase-{one.id}">{t('ui.settings.certificate_passphrase')}</label></dt>
      <dd>
        <span class="box"><input id="passphrase-{one.id}" bind:this={inputs[one.id]} type="password" autocomplete="off" placeholder={one.hasPassphrase ? t('ui.settings.certificate_passphrase_kept') : t('ui.settings.proxy_optional')} /></span>
      </dd>
      <dt id="enabled-{one.id}">{t('ui.settings.certificate_use')}</dt>
      <dd>
        <span class="line">
          <Segments labelledby="enabled-{one.id}" items={[{ id: 'yes', label: t('ui.settings.yes') }, { id: 'no', label: t('ui.settings.no') }]} value={one.disabled ? 'no' : 'yes'} onchange={(id) => (one.disabled = id === 'no')} />
          <Button variant="quiet" onclick={() => (form.certificates = form.certificates.filter((other) => other.id !== one.id))}>{t('ui.settings.certificate_remove')}</Button>
        </span>
      </dd>
    </dl>
    {#if problems.certificates && isIncomplete(one)}<p class="note bad"><Icon name="alert" small />{t(problems.certificates)}</p>{/if}
  </fieldset>
{/each}
<p><Button onclick={add}>{t('ui.settings.certificate_add')}</Button></p>

<style>
  .lead { margin-bottom: var(--s5); color: var(--text2) }
  fieldset { max-width: 670px; margin: var(--s5) 0; padding: var(--s4); border: 1px solid var(--rule) }
  legend { padding: 0 var(--s3); color: var(--text2) }
  .line .wide { width: auto; flex: 1 1 200px }
</style>
