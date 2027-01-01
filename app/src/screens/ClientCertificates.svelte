<script lang="ts">
  import { tick } from 'svelte'
  import AuthField from '../components/AuthField.svelte'
  import Button from '../components/Button.svelte'
  import Issues from '../components/Issues.svelte'
  import Segments from '../components/Segments.svelte'
  import type { ClientCertificate } from '../lib/api'
  import { type Key, t } from '../lib/i18n.svelte'
  import { certificateKind, certificatesOf, certificatesPlace, withCertificates } from '../lib/network'
  import { authFieldId, issuesAt } from '../lib/places'
  import { pickFiles } from '../lib/state/compose'
  import { useWorkspace } from '../lib/state/context'
  import type { OpenDocument } from '../lib/state/documents.svelte'

  /** Certificats client que déclare la collection, ou un environnement : ils passent avant ceux des réglages d'IamApi. */
  let { doc }: { doc: OpenDocument } = $props()
  const ws = useWorkspace()
  const place = $derived(certificatesPlace(doc.kind))
  const rows = $derived(certificatesOf(doc.kind, doc.value))
  let add: HTMLButtonElement | undefined = $state()

  const write = (next: Array<ClientCertificate>) => ws.documents.editValue(doc, (file) => withCertificates(doc.kind, file, next))
  const change = (i: number, part: ClientCertificate) => write(rows.with(i, { ...rows[i], ...part }))
  const nameOf = (i: number) => String(rows[i]?.domain ?? '') || t('ui.table.row', { position: i + 1 })

  async function append() {
    write([...rows, { domain: '', type: 'pem', certificateFilePath: '' }])
    await tick()
    document.getElementById(authFieldId(`${rows.length - 1}/domain`))?.focus()
  }
  async function pick(i: number, name: 'certificateFilePath' | 'privateKeyFilePath' | 'pkcs12FilePath') {
    const before = rows[i]
    const [path] = await pickFiles(ws, doc, false, true)
    // Le fichier a pu être relu pendant le dialogue du système.
    if (path !== undefined && rows[i] && rows[i].domain === before?.domain) change(i, { [name]: path })
  }
  async function remove(i: number) {
    // Une phrase de passe qui attend le coffre se retrouve par son rang : elle y va d'abord.
    if (!(await ws.settle(doc.id))) return
    add?.focus()
    write(rows.toSpliced(i, 1))
  }
  /** Le coffre a répondu : la ligne est peut-être partie. */
  function keep(i: number, passphrase: string): boolean {
    if (rows[i]) change(i, { passphrase })
    return Boolean(rows[i])
  }
</script>

{#snippet file(i: number, name: 'certificateFilePath' | 'privateKeyFilePath' | 'pkcs12FilePath', label: Key)}
  <AuthField {doc} base={place} name="{i}/{name}" label={t(label)} value={String(rows[i]?.[name] ?? '')} onchange={(path) => change(i, { [name]: path })}>
    {#snippet action()}<Button aria-label={t('ui.action.on', { action: t('ui.settings.certificate_choose'), label: t(label) })} onclick={() => pick(i, name)}>{t('ui.settings.certificate_choose')}</Button>{/snippet}
  </AuthField>
{/snippet}

<div>
  {#each rows as one, i (i)}
    {const kind = $derived(certificateKind(one))}
    <fieldset>
      <legend>{t('ui.settings.certificate_of', { domain: nameOf(i) })}</legend>
      <dl class="settings">
        <AuthField {doc} base={place} name="{i}/domain" label={t('ui.settings.certificate_domain')} value={String(one.domain ?? '')} placeholder={t('ui.settings.certificate_domain_example')} onchange={(domain) => change(i, { domain })} />
        <dt id="certificate-kind-{i}">{t('ui.settings.certificate_kind')}</dt>
        <dd><Segments labelledby="certificate-kind-{i}" items={[{ id: 'pem', label: 'PEM' }, { id: 'pkcs12', label: 'PFX (PKCS #12)' }]} value={kind} onchange={(type) => type === kind || change(i, { type })} /></dd>
        {#if kind === 'pem'}
          {@render file(i, 'certificateFilePath', 'ui.settings.certificate_file')}
          {@render file(i, 'privateKeyFilePath', 'ui.settings.certificate_key')}
        {:else}
          {@render file(i, 'pkcs12FilePath', 'ui.settings.certificate_file')}
        {/if}
        <AuthField {doc} base={place} name="{i}/passphrase" label={t('ui.settings.certificate_passphrase')} value={String(one.passphrase ?? '')} onchange={(passphrase) => change(i, { passphrase })} secret={{ name: 'certificate_passphrase', place: (reference) => keep(i, reference), isWanted: () => rows[i] !== undefined }} />
        <dt id="certificate-use-{i}">{t('ui.settings.certificate_use')}</dt>
        <dd class="last">
          <Segments labelledby="certificate-use-{i}" items={[{ id: 'yes', label: t('ui.settings.yes') }, { id: 'no', label: t('ui.settings.no') }]} value={one.disabled === true ? 'no' : 'yes'} onchange={(id) => change(i, { disabled: id === 'no' || undefined })} />
          <Button variant="quiet" aria-label={t('ui.table.remove', { name: nameOf(i) })} onclick={() => remove(i)}>{t('ui.settings.certificate_remove')}</Button>
        </dd>
      </dl>
    </fieldset>
  {/each}
  <Issues issues={issuesAt(doc.issues, place)} {place} />
  <Button bind:element={add} icon="plus" onclick={append}>{t('ui.settings.certificate_add')}</Button>
  <p class="note">{t('ui.certificates.text')}</p>
</div>

<style>
  /* Ses lignes se replient d'après sa largeur, pas celle du volet. */
  div { container-type: inline-size }
  fieldset { min-width: 0; margin: 0 0 var(--s4); padding: var(--s3) var(--s4); border: 1px solid var(--rule) }
  legend { padding: 0 var(--s3); color: var(--text2); overflow-wrap: anywhere }
  .last { display: flex; flex-wrap: wrap; align-items: center; justify-content: space-between; gap: var(--s3) }
</style>
