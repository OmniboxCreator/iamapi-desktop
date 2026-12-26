<script lang="ts">
  import { tick, untrack } from 'svelte'
  import Button from '../components/Button.svelte'
  import Icon from '../components/Icon.svelte'
  import Keys from '../components/Keys.svelte'
  import type { Place, VariableTarget } from '../lib/api'
  import { type Key, list, t } from '../lib/i18n.svelte'
  import { saveVariable, send, targetFor, targetName } from '../lib/state/actions'
  import { useWorkspace } from '../lib/state/context'
  import type { OpenDocument } from '../lib/state/documents.svelte'
  import { hold } from '../lib/state/held.svelte'

  let { doc }: { doc: OpenDocument } = $props()
  const ws = useWorkspace()
  const missing = $derived(ws.contexts.of(doc.id).preview?.missing ?? [])
  const first = $derived(missing[0] ?? null)
  const target = $derived(targetFor(ws, doc, first))
  const place = $derived(ws.collection?.environments.find((environment) => environment.path === target)?.name ?? targetName(ws, target))
  let wantsVault = $state(false)
  const isSecret = $derived(first?.secret || wantsVault)
  const PLACES: Record<Place, Key> = { address: 'ui.auth.in_address', headers: 'ui.request.headers', auth: 'ui.request.auth', body: 'ui.request.body' }

  /** Ce panneau demande-t-il encore cette valeur, ou la demandera-t-il en revenant sur cet onglet ? */
  function isAsked(name: string, where: VariableTarget) {
    const now = ws.contexts.of(doc.id).preview?.missing[0]
    return ws.sends.of(doc.id).broken?.failure.code === 'request.missing_variables' && now?.name === name && targetFor(ws, doc, now) === where
  }
  // Une saisie par variable ; Ctrl+Entrée la range aussi, comme tout ce qui attend.
  const subject = $derived(first ? `missing ${target} ${first.name}` : '')
  const held = $derived.by(() => {
    if (!subject) return null
    return untrack(() => {
      const [name, where] = [first!.name, target]
      return hold(ws, {
        doc: doc.id,
        spot: subject,
        label: `${name}, ${targetName(ws, where)}`,
        save: (value) => saveVariable(ws, doc, { target: where, name, value, secret: isSecret, field: null }),
        isWanted: () => isAsked(name, where),
      })
    })
  })

  async function keep(event: SubmitEvent) {
    event.preventDefault()
    if (!held) return
    if (!held.value) {
      held.failure = ''
      await tick()
      held.failure = t('ui.secret.empty')
    }
    if (!held.value || !(await held.store())) return
    // Tant qu'il manque une valeur, le panneau passe à la suivante.
    if (missing.length === 0) await send(ws, {}, doc)
  }
</script>

<div class="scroll">
  {#if first}
    <div>
      <h2><span class="variable missing">{`{{${first.name}}}`}</span> {t('ui.missing.title', { environment: ws.environmentName })}</h2>
      <p>{t('ui.missing.text')} {t('ui.missing.used_in', { places: first.usedIn.map((used) => t(PLACES[used])).join(', ') || t('ui.missing.in_proxy') })}{#if missing.length > 1} {t('ui.missing.others', { names: missing.slice(1).map((other) => `{{${other.name}}}`).join(', ') })}{/if}</p>
    </div>
    <form onsubmit={keep}>
      <h3><label for="missing-value">{t('ui.missing.value_for', { place })}</label></h3>
      <div class="line">
        <div class="box"><input id="missing-value" class="mono" type={isSecret ? 'password' : 'text'}  value={held?.value ?? ''} oninput={(event) => held?.set(event.currentTarget.value)} autocomplete="off" spellcheck="false" aria-invalid={Boolean(held?.failure) || undefined} aria-describedby="missing-note" {@attach (node) => node.focus()} /></div>
        <Button type="submit" variant="strong">{t('ui.missing.keep')}<Keys keys={['Enter']} /></Button>
      </div>
      {#if !first.secret}<label class="note"><input type="checkbox" bind:checked={wantsVault} />{t('ui.missing.is_secret')}</label>{/if}
      {#if held?.failure}
        <p class="note bad" id="missing-note" role="alert"><Icon name="alert" /><span>{held.failure}</span></p>
      {:else}
        <p class="note" id="missing-note"><Icon name={isSecret ? 'lock' : 'collection'} /><span>{isSecret ? t('ui.missing.in_vault') : t('ui.missing.in_file', { place: targetName(ws, target) })}</span></p>
      {/if}
    </form>
    {#if first.elsewhere.length}
      <div>
        <h3>{t('ui.missing.elsewhere')}</h3>
        <p class="line">
          {t('ui.missing.elsewhere_text', { names: list(first.elsewhere) })}
          <Button shortcut="environment" onclick={() => document.getElementById('environment')?.click()}>{t('ui.environment.change_short')}</Button>
        </p>
      </div>
    {/if}
    <p><Button variant="quiet" onclick={() => send(ws, { allowMissing: true })}>{t('ui.missing.send_anyway')}</Button></p>
  {:else}
    <p>{t('ui.missing.filled')}</p>
    <p><Button shortcut="send" onclick={() => send(ws)}>{t('ui.action.retry')}</Button></p>
  {/if}
</div>

<style>
  .scroll { padding: var(--s5) 18px var(--s6); display: grid; align-content: start; gap: var(--s5) }
  .scroll > * { max-width: 680px }
  h2 { font-size: var(--t5); line-height: 1.35; text-wrap: balance; overflow-wrap: anywhere }
  h2 .variable { font-family: var(--mono); font-size: .92em }
  h2 + p { margin-top: 6px }
  h3 { font-size: var(--t3); margin-bottom: var(--s3) }
  p { color: var(--text2) }
  .line { display: flex; gap: 8px; align-items: center; flex-wrap: wrap }
  .box { flex: 1 }
  .line :global(.strong) { height: 30px }
  label.note { align-items: center }
</style>
