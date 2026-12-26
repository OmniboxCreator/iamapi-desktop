<script lang="ts">
  import { tick } from 'svelte'
  import Button from '../components/Button.svelte'
  import Dialog from '../components/Dialog.svelte'
  import Icon from '../components/Icon.svelte'
  import Keys from '../components/Keys.svelte'
  import type { Failure } from '../lib/api'
  import { failureOf } from '../lib/api/failure'
  import { failureText, t } from '../lib/i18n.svelte'
  import { useWorkspace } from '../lib/state/context'

  /**
   * Coffre fermé : l'ouvrir, en créer un, ou dire pourquoi il ne s'ouvre pas. La phrase n'est lue que dans le champ, au
   * moment de la donner à Rust : jamais dans un état, ni dans un message. Chaque essai remplace les champs, ce qui oublie
   * aussi leurs annulations.
   */
  let { isGesture }: { isGesture: boolean } = $props()
  const ws = useWorkspace()
  const { vault } = $derived(ws)
  const refused = $derived(vault.type === 'unavailable' ? vault.failure : null)
  const canCreate = $derived(vault.type === 'unavailable' && vault.canCreate)
  const isAsking = $derived(vault.type === 'locked' || canCreate)
  /** Un trousseau en panne répondra peut-être ; un coffre abîmé, non : ne pas promettre un geste impossible. */
  const mayRetry = $derived(isGesture || refused?.code !== 'secrets.damaged')
  let attempt = $state(0)
  let failure = $state('')
  let isOpening = $state(false)
  let fields: HTMLElement | undefined = $state()

  const answer = (isSettled: boolean) => ws.gate.answer('vault', isSettled)
  /** `null` : rien à donner, `failure` dit pourquoi. */
  function read(): string | null {
    const [first = '', again = first] = [...fields!.querySelectorAll('input')].map((input) => input.value)
    failure = first === '' ? t('ui.vault.empty') : again !== first ? t('ui.vault.mismatch') : ''
    return failure ? null : first
  }
  async function renew() {
    attempt++
    await tick()
    fields?.querySelector('input')?.focus()
  }
  async function submit() {
    // Refaire le geste redemande déjà la clé au trousseau.
    if (!isAsking && (isGesture || !mayRetry)) return answer(isGesture)
    if (isOpening) return
    // Sans phrase à donner, Rust n'interroge que le trousseau.
    const passphrase = isAsking ? read() : ''
    if (passphrase === null) return renew()
    failure = ''
    isOpening = true
    const refusal = await ws.api.vaultUnlock({ passphrase }).then((): Failure | null => null, failureOf)
    isOpening = false
    if (!refusal) return answer(true)
    failure = isAsking ? failureText(refusal) : t('ui.vault.still_refused')
    if (isAsking) await renew()
  }
  // Ouvert par une autre voie : le trousseau a fini par répondre.
  $effect(() => {
    if (vault.type === 'ready' && !isOpening) answer(true)
  })
</script>

{#snippet field(id: string, label: string)}
  <label for={id}>{label}</label>
  <div class="box"><input {id} type="password" autocomplete="off" spellcheck="false" data-first={id === 'passphrase' ? '' : undefined} readonly={isOpening} aria-invalid={failure !== '' || undefined} aria-describedby={failure ? 'vault-failure' : undefined} /></div>
{/snippet}

<Dialog title={canCreate ? t('ui.vault.create_title') : isAsking ? t('ui.vault.open_title') : t('ui.vault.refused_title')} icon={isAsking ? 'lock' : 'alert'} describedby="vault-text" onclose={() => answer(false)} onsubmit={submit}>
  <div id="vault-text">
    {#if refused}<p>{refused.code === 'secrets.no_key' ? t('ui.vault.no_keyring') : failureText(refused)}</p>{/if}
    {#if canCreate}<p>{t('ui.vault.create_text')}</p>{:else if isAsking}<p>{t('ui.vault.open_text')}</p>{/if}
  </div>
  {#if isAsking}
    <div bind:this={fields}>
      {#key attempt}
        {@render field('passphrase', t('ui.vault.passphrase'))}
        {#if canCreate}{@render field('passphrase-again', t('ui.vault.again'))}{/if}
      {/key}
    </div>
  {/if}
  {#if failure}<p class="note bad" id="vault-failure" role="alert">{failure}</p>{/if}
  {#if canCreate}<p class="warning"><Icon name="alert" /><span>{t('ui.vault.forgotten')}</span></p>{/if}
  {#snippet footer()}
    <Button data-first={isAsking || mayRetry ? undefined : ''} onclick={() => answer(false)}>{isAsking || isGesture ? t('ui.action.cancel') : t('ui.action.close')}{#if isAsking || mayRetry}<Keys keys={['Escape']} />{/if}</Button>
    {#if isGesture && canCreate && refused?.code === 'secrets.keyring'}<Button onclick={() => answer(true)}>{t('ui.vault.retry_keyring')}</Button>{/if}
    {#if isAsking}
      <Button type="submit" variant="strong">{canCreate ? t('ui.vault.create') : t('ui.vault.open')}<Keys keys={['Enter']} /></Button>
    {:else if mayRetry}
      <Button type="submit" variant="strong" data-first>{t('ui.action.try_again')}<Keys keys={['Enter']} /></Button>
    {/if}
  {/snippet}
</Dialog>

<style>
  p { color: var(--text2); overflow-wrap: anywhere }
  p + p { margin-top: 6px }
  label { display: block; margin: var(--s4) 0 6px; color: var(--text2) }
  .warning { display: flex; gap: var(--s3); margin-top: var(--s5); padding: 8px 10px; background: var(--bg2); color: var(--text); border-left: 3px solid var(--env-line) }
  .warning :global(svg) { margin-top: 2px; color: var(--warn) }
</style>
