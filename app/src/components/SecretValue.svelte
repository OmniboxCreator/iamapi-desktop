<script lang="ts">
  import { tick, untrack } from 'svelte'
  import type { FileVariable, Variable } from '../lib/api'
  import { type Key, t } from '../lib/i18n.svelte'
  import { placeOf, readAt } from '../lib/places'
  import { saveVariable, secretsHeldBack, targetName } from '../lib/state/actions'
  import { useWorkspace } from '../lib/state/context'
  import type { OpenDocument } from '../lib/state/documents.svelte'
  import { hold, lineSpots, variableSpot } from '../lib/state/held.svelte'
  import { Revealed } from '../lib/state/revealed.svelte'
  import { DOTS } from '../lib/template'
  import { employedAt, secretsNamed } from '../lib/variables'
  import Button from './Button.svelte'
  import Icon from './Icon.svelte'

  type Props = {
    doc: OpenDocument
    variable: Variable
    /** Dans un tableau, sans la note sur l'origine, déjà écrite à côté. */
    isBare?: boolean
    /** Pourquoi la valeur ne se montre pas, à la place de « sans valeur ». */
    reason?: string
    /** Repère de sa ligne, dans le tableau du document. Absent : celle que le cœur emploie sous ce nom. */
    spot?: string
  }
  let { doc, variable, isBare = false, reason, spot }: Props = $props()
  const ws = useWorkspace()
  const id = $props.id()
  const { origin, name } = untrack(() => variable)
  /** Écrite par un script : elle se lit, mais aucun document ni coffre ne la garde. */
  const isKept = origin.level !== 'session'
  const shown = new Revealed<string>()
  const lines = () => (readAt(doc.value, placeOf(doc.kind, 'variables')) ?? []) as Array<FileVariable>
  /** Sa ligne est encore là, secrète et sous ce nom : sinon, ranger la valeur la déclarerait de nouveau. */
  const isDeclared = () => origin.path !== null || secretsNamed([lines()[lineSpots(lines()).indexOf(held.slot.spot)] ?? {}], name).length > 0
  const refusal = (code: Key, params = {}) => Promise.reject({ code, params, field: null })
  /** Aussi appelée par un envoi ou un enregistrement, sans passer par le bouton. */
  async function save(value: string) {
    if (!name) return refusal('ui.variables.name_first')
    if (!isDeclared()) return refusal('ui.variables.gone', { name })
    if (origin.path === null && secretsNamed(lines(), name).length > 1) return refusal('ui.variables.secret_twice', { name })
    await saveVariable(ws, doc, { target: origin.path, name, value, secret: true, field: null, isDeclared: origin.path === null })
  }
  const employed = () => (origin.path === null ? lineSpots(lines())[employedAt(lines(), name)] : undefined)
  const held = untrack(() => hold(ws, { doc: doc.id, spot: spot ?? employed() ?? variableSpot(origin.path, name), label: `${name}, ${targetName(ws, origin.path)}`, save, isWanted: isDeclared }))
  /** Dit sans alarme : rien ne manque peut-être. */
  const known = $derived(reason ?? secretsHeldBack(ws, doc))
  /** Vide : le champ est ouvert, rien n'y est encore tapé. */
  const isReplacing = $derived(held.value !== null)
  let editButton: HTMLButtonElement | undefined = $state()
  let moreButton: HTMLButtonElement | undefined = $state()

  const reveal = () => shown.toggle(() => ws.attempt(ws.api.secretReveal({ doc: doc.id, name })))
  async function copy() {
    if ((await ws.attempt(ws.api.secretCopy({ doc: doc.id, name }).then(() => true))) !== null) ws.say('ui.secret.copied')
  }

  async function stop() {
    held.set(null)
    await tick()
    // Le crayon, ou le menu qui le remplace dans un volet étroit.
    ;(editButton?.offsetParent ? editButton : moreButton)?.focus()
  }
  async function replace() {
    if (!held.value || !(await held.store()) || held.dropped) return
    ws.say('ui.secret.replaced', { name })
    await stop()
  }
  function onkeydown(event: KeyboardEvent) {
    if (event.key === 'Enter' && !event.ctrlKey) void replace()
    else if (event.key === 'Escape') void stop()
    else return
    event.preventDefault()
  }

  async function forget() {
    const choice = await ws.dialogs.ask({
      title: t('ui.secret.forget_title', { name }),
      text: t('ui.secret.forget_text'),
      choices: [
        { id: 'cancel', label: t('ui.action.cancel'), keys: ['Escape'] },
        { id: 'forget', label: t('ui.secret.forget'), style: 'strong' },
      ],
      initial: 'cancel',
      warning: 'alert',
    })
    if (choice !== 'forget') return
    shown.hide()
    await ws.attempt(ws.api.secretForget({ doc: doc.id, target: origin.path, name }))
    await ws.contexts.refresh(doc)
  }

  /** Volet étroit : un seul bouton, et la valeur garde sa place. */
  function showActions(event: MouseEvent) {
    const actions: Record<string, () => unknown> = { reveal, copy, replace: () => held.set(''), forget }
    const labels = { reveal: shown.value === null ? t('ui.secret.show') : t('ui.secret.hide'), copy: t('ui.secret.copy'), replace: t('ui.secret.replace'), forget: t('ui.secret.forget') }
    const items = Object.entries(labels).map(([id, label]) => ({ id, label, danger: id === 'forget' }))
    ws.popups.open({
      anchor: event.currentTarget as HTMLElement,
      label: t('ui.secret.actions', { name }),
      items: items.filter(({ id }) => (isKept || (id !== 'replace' && id !== 'forget')) && (id === 'replace' || !variable.missing)),
      pick: (id) => actions[id]?.(),
    })
  }

  // Changer d'onglet démonte ce composant : la valeur montrée ne revient pas avec lui.
  $effect(() => shown.hide)
  /** Tout juste ouvert. Une valeur déjà tapée revient avec sa ligne sans reprendre le focus : son nom est peut-être en train de changer. */
  const focusEmpty = (node: HTMLElement) => untrack(() => held.value === '' && node.focus())
</script>

<svelte:window onblur={shown.hide} />

{#if isReplacing}
  <div class="box">
    <input
      type="password"
      value={held.value ?? ''}
      aria-label={t('ui.secret.new_value', { name })}
      aria-invalid={held.failure !== '' || undefined}
      aria-describedby={held.failure ? id : undefined}
      autocomplete="off"
      oninput={(event) => held.set(event.currentTarget.value)}
      {onkeydown}
      {@attach (node) => void focusEmpty(node)}
    />
    <Button variant="icon" icon="check" label={t('ui.action.save')} onclick={replace} />
    <Button variant="icon" icon="close" label={t('ui.action.cancel')} onclick={stop} />
  </div>
  {#if held.failure}<p class="note bad" {id} role="alert">{held.failure}</p>{/if}
{:else}
  <div class={['box fixed', { bare: isBare }]}>
    <span data-tip={(variable.missing && known) || undefined} class={['value', { mono: !variable.missing, bad: variable.missing && known === null, away: variable.missing && known !== null }]}>
      {#if variable.missing}{known ?? t('ui.variables.missing')}{:else if variable.secret}{shown.value ?? DOTS}{:else}{variable.value}{/if}
    </span>
    {#if variable.secret}
      <span class="wide">
        {#if !variable.missing}
          <Button variant="icon" icon="eye" label={t(shown.value === null ? 'ui.secret.show_of' : 'ui.secret.hide_of', { name })} aria-pressed={shown.value !== null} onclick={reveal} />
          <Button variant="icon" icon="copy" label={t('ui.secret.copy_of', { name })} onclick={copy} />
          {#if isKept}<Button variant="icon" icon="close" label={t('ui.secret.forget_of', { name })} onclick={forget} />{/if}
        {/if}
        {#if isKept}<Button variant="icon" icon="edit" label={t('ui.secret.replace_of', { name })} bind:element={editButton} onclick={() => held.set('')} />{/if}
      </span>
      {#if isBare}<span class="narrow"><Button variant="icon" icon="more" label={t('ui.secret.actions', { name })} aria-haspopup="menu" bind:element={moreButton} onclick={showActions} /></span>{/if}
    {/if}
  </div>
{/if}
{#if !isBare}
  <p class="note">
    <Icon name={variable.secret ? 'lock' : 'arrow'} />
    <span>{variable.secret ? t('ui.secret.where', { place: targetName(ws, origin) }) : targetName(ws, origin)}</span>
  </p>
{/if}

<style>
  .fixed { border-style: dashed; padding-right: 2px }
  /* `width` : son texte, sans retour à la ligne, élargirait sinon la colonne et pousserait la suivante hors du volet. */
  .value { flex: 1; width: 0; min-width: 100px; padding: 0 10px; line-height: 1; overflow: hidden; text-overflow: ellipsis; white-space: nowrap }
  .away { color: var(--text2) }
  /* Dans une colonne étroite, les douze points tiennent avec leurs quatre boutons. */
  .bare .value { padding-right: 0 }
  .note { line-height: 1.4 }
  .note :global(svg) { color: var(--text3) }
  .wide { display: flex }
  .narrow { display: none }
  @container (max-width: 520px) { .bare .wide { display: none } .bare .narrow { display: flex } }
</style>
