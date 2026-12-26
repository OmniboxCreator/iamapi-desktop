<script lang="ts">
  import { onDestroy, tick, untrack } from 'svelte'
  import { t } from '../lib/i18n.svelte'
  import { storeSecret, targetFor, targetName } from '../lib/state/actions'
  import { useWorkspace } from '../lib/state/context'
  import type { OpenDocument } from '../lib/state/documents.svelte'
  import { hold } from '../lib/state/held.svelte'
  import { hasPlainText } from '../lib/template'
  import { maskOf } from '../lib/variables'
  import ClearValue from './ClearValue.svelte'
  import VariableField from './VariableField.svelte'

  type Props = {
    doc: OpenDocument
    value: string
    label: string
    /** Pointeur du champ dans le document : Rust s'en sert pour imposer le coffre. */
    field: string
    /** Nom de la variable à créer. */
    name: string
    onchange: (value: string) => void
    /** Écrit la référence une fois la valeur au coffre, dans le champ de ce repère. Faux : depuis, il a disparu ou désigne autre chose. */
    place: (reference: string, spot: string) => boolean
    /** Repère de la valeur qui attend le coffre, si le pointeur peut changer. */
    spot?: string
    /** Vrai si un champ montrera encore la valeur qui attend sous ce repère, dans ce volet ou en y revenant. */
    isWanted: (spot: string) => boolean
    id?: string
    isOff?: boolean
    /** Ce que l'écran autour en dit : champ refusé, et l'élément qui l'explique. */
    invalid?: boolean
    describedby?: string
    onpaste?: (event: ClipboardEvent) => void
  }
  let { doc, value, label, field, name, onchange, place, spot = field, isWanted, id, isOff, invalid = false, describedby, onpaste }: Props = $props()
  const ws = useWorkspace()
  /** Vidé, ou rempli d'une référence pendant que le coffre répondait : ce que l'on y a mis reste. */
  const write = (reference: string): boolean => held.value !== null && place(reference, held.slot.spot)
  const held = untrack(() => hold(ws, { doc: doc.id, spot, label, isWanted, isInDocument: (): boolean => held.value === value, save: (typed, again) => storeSecret(ws, doc, { name, value: typed, field, place: write, again }) }))
  const errorId = $props.id()
  /** Écrite en clair dans le fichier, qui la porte toujours. */
  const mask = $derived(held.value === null ? maskOf(value) : null)
  const isLost = $derived(doc.issues.some((issue) => issue.code === 'ui.secret_lost' && issue.field === field))
  const shown = $derived(held.value ?? (mask ? '' : value))
  let root: HTMLElement
  const isWaiting = $derived(hasPlainText(shown))
  const destination = $derived(targetName(ws, targetFor(ws, doc, null)))

  // Une valeur arrivée en clair, collée ou d'une ligne qui vient de prendre ce nom, attend le coffre comme une frappe.
  $effect(() => {
    if (held.value === null && hasPlainText(value)) held.set(value)
  })
  // Un en-tête a changé de nom, ou de rang parmi ses homonymes : la valeur qui attend le suit.
  $effect(() => void Object.assign(held.slot, { spot, label }))
  // Sans compter sur `blur` : WebKitGTK ne l'émet pas quand un champ quitte la page. Une valeur que le document porte
  // déjà n'est pas perdue, elle : elle attend le prochain envoi, ou plus rien si la ligne a changé de nom. Taper
  // « Cookies » passe par « Cookie » sans que rien ne parte au coffre.
  onDestroy(async () => {
    const isInDocument = held.value === value
    // Le tableau apprend qu'il quitte l'écran juste après ses champs.
    await Promise.resolve()
    if (isInDocument) return isWanted(held.slot.spot) ? undefined : held.set(null)
    if (!(await held.store())) ws.dialogs.fail(held.refusal)
  })

  async function storeClear(name: string) {
    const typed = await ws.attempt(ws.api.secretReveal({ doc: doc.id, name }))
    if (typed === null) return
    held.set(typed)
    if (await held.store()) return
    // Le fichier la porte toujours : elle n'a pas à attendre ici, ni à retenir l'onglet.
    const { failure } = held
    held.set(null)
    ws.dialogs.fail(failure)
  }
  async function retype() {
    onchange('')
    await tick()
    root.querySelector('input')?.focus()
  }

  function edit(text: string) {
    held.set(hasPlainText(text) ? text : null)
    if (held.value === null) onchange(text)
  }
</script>

<span class="secret" bind:this={root}>
  {#if mask && !isLost}
    <ClearValue {doc} {mask} {label} onstore={() => storeClear(mask)} onreplace={retype} />
  {:else}
    <VariableField
      {id}
      {label}
      variables={ws.contexts.of(doc.id).variables}
      {isOff}
      value={shown}
      concealed={isWaiting}
      onchange={edit}
      onblur={held.store}
      onenter={held.store}
      {onpaste}
      placeholder={t('ui.secret.placeholder')}
      invalid={held.failure !== '' || isLost || invalid}
      describedby={[(held.failure || isWaiting) && errorId, describedby].filter(Boolean).join(' ') || undefined}
    />
  {/if}
  {#if held.failure}
    <span class="bad message" id={errorId} role="alert">{held.failure}</span>
  {:else if isWaiting}
    <span class="message" id={errorId}>{t('ui.secret.goes_to', { place: destination })}</span>
  {/if}
</span>

<style>
  .secret { position: relative; display: flex; flex: 1; min-width: 0; height: 100% }
  .message { position: absolute; z-index: 4; top: calc(100% + 3px); left: 0; padding: 4px 8px; font-size: var(--t2); line-height: 1.4; background: var(--bg3); border: 1px solid var(--edge-strong); border-radius: var(--r1); box-shadow: var(--shadow) }
</style>
