<script lang="ts">
  import { tick, untrack } from 'svelte'
  import Button from '../components/Button.svelte'
  import Dialog from '../components/Dialog.svelte'
  import Icon from '../components/Icon.svelte'
  import Keys from '../components/Keys.svelte'
  import { failureOf } from '../lib/api/failure'
  import { failureText, t } from '../lib/i18n.svelte'
  import { saveVariable, targetName } from '../lib/state/actions'
  import { useWorkspace } from '../lib/state/context'
  import type { Naming } from '../lib/state/naming'

  /** Change la valeur d'une variable là où elle est déclarée, sans quitter la requête. Sinon, la déclare. */
  let props: { asked: Extract<Naming, { kind: 'edit' }> } = $props()
  // Retenus : refermer ce dialogue vide la demande, et l'environnement ne change pas derrière lui.
  const { doc, name, variable, target } = untrack(() => props.asked)
  const ws = useWorkspace()
  const place = $derived(targetName(ws, target))
  const openLabel = $derived(t(target === null ? 'ui.advice.scheme_owner_do' : 'ui.auth.open', { place }))
  const isNew = variable === null || variable.missing
  let value = $state(variable?.written ?? '')
  let wantsVault = $state(false)
  const isSecret = $derived(variable?.secret || wantsVault)
  const isLong = (variable?.written ?? '').includes('\n')
  let failure = $state('')
  /** Le bouton reste actif : éteint, il perdrait le focus. */
  let isSaving = false
  const close = () => (ws.naming = null)

  async function submit() {
    if (isSaving) return
    isSaving = true
    // Retiré d'abord : le même refus deux fois de suite se relit.
    failure = ''
    await tick()
    try {
      // Le coffre ne garde pas une valeur vide.
      if (isSecret && !value) throw { code: 'ui.secret.empty', params: {}, field: null }
      await saveVariable(ws, doc, { target, name, value, secret: isSecret, field: null })
      close()
      ws.say('ui.variables.edited', { name, place })
    } catch (reason) {
      failure = failureText(failureOf(reason))
    } finally {
      isSaving = false
    }
  }
  async function openHolder() {
    close()
    await tick()
    if (doc.collection && target !== null && !(await ws.open(doc.collection, target, false))) return
    ws.requestTab = 'variables'
  }
</script>

<Dialog low size="wide" title={t(isNew ? 'ui.variables.fill_title' : 'ui.variables.edit_title', { name })} icon="edit" onclose={close} onsubmit={submit}>
  <label for="variable-value">{isSecret && !isNew ? t('ui.secret.new_value', { name }) : t('ui.table.value')}</label>
  <div class={['box', { long: isLong }]}>
    {#if isLong}
      <textarea id="variable-value" class="mono" data-first rows="6" spellcheck="false" bind:value aria-invalid={failure !== '' || undefined} aria-describedby="{failure ? 'variable-failure ' : ''}variable-note"></textarea>
    {:else}
      <input id="variable-value" class="mono" data-first type={isSecret ? 'password' : 'text'} autocomplete="off" spellcheck="false" {value} aria-invalid={failure !== '' || undefined} aria-describedby="{failure ? 'variable-failure ' : ''}variable-note" oninput={(event) => (value = event.currentTarget.value)} {@attach (node) => node.select()} />
    {/if}
  </div>
  {#if variable === null}<label class="option"><input type="checkbox" bind:checked={wantsVault} />{t('ui.missing.is_secret')}</label>{/if}
  {#if failure}<p class="note bad" id="variable-failure" role="alert"><Icon name="alert" /><span>{failure}</span></p>{/if}
  <p class="note" id="variable-note"><Icon name={isSecret ? 'lock' : 'arrow'} /><span>{isSecret ? t('ui.secret.where', { place }) : target === null ? t('ui.variables.in_draft', { place }) : t('ui.missing.in_file', { place })}</span></p>
  {#snippet footer()}
    <span class="holder"><Button variant="quiet" onclick={openHolder}><span class="place" title={openLabel}>{openLabel}</span></Button></span>
    <Button onclick={close}>{t('ui.action.cancel')}<Keys keys={['Escape']} /></Button>
    <Button type="submit" variant="strong">{t('ui.action.save')}{#if !isLong}<Keys keys={['Enter']} />{/if}</Button>
  {/snippet}
</Dialog>

<style>
  label[for] { display: block; margin-bottom: 6px; color: var(--text2) }
  .long { height: auto }
  textarea { flex: 1; min-width: 0; padding: 6px 10px; background: none; border: 0; line-height: 1.5; resize: vertical }
  textarea:focus-visible { outline: none }
  .option { display: flex; align-items: center; gap: var(--s3); min-height: 24px; margin-top: var(--s3); cursor: pointer }
  /* Base nulle : un nom d'environnement long se coupe, il ne pousse pas « Enregistrer » sur un second rang. */
  .holder { display: flex; flex: 1 1 0; min-width: 0; margin-left: -8px }
  .holder :global(button) { flex: 0 1 auto; min-width: 0 }
  .place { overflow: hidden; text-overflow: ellipsis }
</style>
