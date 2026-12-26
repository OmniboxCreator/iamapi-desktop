<script lang="ts">
  import { type Key, t } from '../lib/i18n.svelte'
  import { useWorkspace } from '../lib/state/context'
  import type { OpenDocument } from '../lib/state/documents.svelte'
  import { Revealed } from '../lib/state/revealed.svelte'
  import { DOTS } from '../lib/template'
  import Button from './Button.svelte'

  type Props = {
    doc: OpenDocument
    /** Repère de la valeur : `$masked:/http/auth/password`. */
    mask: string
    label: string
    onstore: () => unknown
    /** Vide le champ, pour en taper une autre. */
    onreplace: () => void
  }
  /** Valeur sensible que le fichier porte en clair : cachée ici, et un geste pour l'en sortir. */
  let { doc, mask, label, onstore, onreplace }: Props = $props()
  const ws = useWorkspace()
  const shown = new Revealed<string>()
  const reveal = () => shown.toggle(() => ws.attempt(ws.api.secretReveal({ doc: doc.id, name: mask })))
  $effect(() => shown.hide)
  const isShown = $derived(shown.value !== null)
  /** Chaque bouton nomme son champ : un tableau en a plusieurs pareils. */
  const on = (action: Key) => t('ui.action.on', { action: t(action), label })

  /** Cellule étroite : un seul bouton. */
  function showActions(event: MouseEvent) {
    const actions: Record<string, () => unknown> = { reveal, store: onstore, replace: onreplace }
    const labels = { reveal: isShown ? t('ui.secret.hide') : t('ui.secret.show'), store: t('ui.variables.to_vault'), replace: t('ui.secret.replace') }
    ws.popups.open({
      anchor: event.currentTarget as HTMLElement,
      label: t('ui.secret.actions', { name: label }),
      items: Object.entries(labels).map(([id, text]) => ({ id, label: text })),
      pick: (id) => actions[id]?.(),
    })
  }
</script>

<svelte:window onblur={shown.hide} />

<span class="clear" role="group" aria-label={label}>
  <span class={['value mono', { shown: isShown }]}>{shown.value ?? DOTS}</span>
  <span class="tag warn">{t('ui.secret.in_file')}</span>
  <span class="wide">
    <Button variant="icon" icon="eye" label={on(isShown ? 'ui.secret.hide' : 'ui.secret.show')} aria-pressed={isShown} onclick={reveal} />
    <Button variant="icon" icon="lock" label={on('ui.variables.to_vault')} onclick={onstore} />
    <Button variant="icon" icon="edit" label={on('ui.secret.replace')} onclick={onreplace} />
  </span>
  <span class="narrow"><Button variant="icon" icon="more" label={t('ui.secret.actions', { name: label })} aria-haspopup="menu" onclick={showActions} /></span>
</span>

<style>
  .clear { container-type: inline-size; display: flex; flex: 1; align-items: center; min-width: 0; width: 100%; height: 100%; min-height: 28px; padding: 0 2px 0 10px }
  .value { flex: 1; min-width: 0; line-height: 1.4; overflow: hidden; text-overflow: ellipsis; white-space: nowrap }
  .tag { padding: 0 6px; font-size: var(--t2); line-height: 1.4; white-space: nowrap }
  .wide { display: flex }
  .narrow { display: none; margin-left: auto }
  @container (max-width: 330px) {
    .wide, .value:not(.shown), .value.shown + .tag { display: none }
    .narrow { display: flex }
    .tag { min-width: 0; padding: 0; overflow: hidden; text-overflow: ellipsis }
  }
</style>
