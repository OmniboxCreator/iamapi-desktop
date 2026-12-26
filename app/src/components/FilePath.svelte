<script lang="ts">
  import type { Snippet } from 'svelte'
  import { t } from '../lib/i18n.svelte'
  import { fileFailure } from '../lib/places'
  import { useWorkspace } from '../lib/state/context'
  import type { OpenDocument } from '../lib/state/documents.svelte'
  import Button from './Button.svelte'
  import VariableField from './VariableField.svelte'

  type Props = {
    doc: OpenDocument
    value: string
    label: string
    /** Pointeur de ce chemin : le cœur y rattache un fichier absent, ou hors de la collection. */
    field: string
    onchange: (path: string) => void
    /** Ouvre le dialogue du système. */
    onpick: () => unknown
    isOff?: boolean
    /** Élément qui dit pourquoi ce fichier est refusé. */
    troubleId?: string
    /** Boutons de plus, après « Choisir ». */
    children?: Snippet
  }
  /** Chemin d'un fichier à joindre : choisi, ou tapé avec ses `{{…}}`. */
  let { doc, value, label, field, onchange, onpick, isOff = false, troubleId, children }: Props = $props()
  const ws = useWorkspace()
  const isRefused = $derived(fileFailure(ws.contexts.of(doc.id).failure, field) !== null)
</script>

<div class="holder"><span class="path">
  <VariableField {value} {label} variables={ws.contexts.of(doc.id).variables} {isOff} placeholder={t('ui.files.path')} invalid={isRefused} describedby={isRefused ? troubleId : undefined} isTail {onchange} />
  {#if value}<span class="acts"><Button variant="icon" icon="open" label={t('ui.action.on', { action: t('ui.files.pick_other'), label })} onclick={onpick} />{@render children?.()}</span>{:else}<span class="pick"><Button icon="open" label={t('ui.action.on', { action: t('ui.files.pick'), label })} onclick={onpick}><span class="wide">{t('ui.files.pick')}</span></Button></span>{@render children?.()}{/if}
</span></div>

<style>
  .holder { container-type: inline-size }
  .path { display: flex; align-items: center; height: 29px; padding-right: 2px }
  .acts { display: flex }
  /* Colonne étroite : le nom du fichier prend toute la place, les gestes viennent avec le pointeur ou le focus. */
  @container (max-width: 230px) {
    .acts { width: 0; overflow: hidden }
    :global(tr:hover) .acts, .path:focus-within .acts { width: auto; overflow: visible }
    /* Vide, le champ garde de quoi taper un chemin. */
    .wide { display: none }
  }
  .pick { padding-right: 2px }
  .pick :global(button) { height: 22px; padding: 0 8px }
</style>
